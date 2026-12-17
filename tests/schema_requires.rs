use serde_json::{json, Value};
use tato::{call_tool, check_source, tool_schemas, tools};

fn schema(contract: &str) -> (String, Value) {
    let src = format!(
        "fn positive(x: Int) -> Bool {{ x > 0 }}\n/// Check.\ntool check(id: Int, other: Int, name: Text, xs: List<Int>) -> Int\n {contract}\n {{ id }}"
    );
    let (items, diagnostics) = check_source(&src);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let schema = tool_schemas(&items.unwrap())["tools"][0]["inputSchema"].clone();
    jsonschema::validator_for(&schema).unwrap();
    (src, schema)
}

#[test]
fn bounds_match_runtime() {
    for contract in [
        "requires id > 0 requires id >= 2 requires id < 5 requires id <= 3",
        "requires text.len(name) >= 3 && text.len(name) <= 20",
        "requires list.len(xs) > 0 && list.len(xs) < 3",
        "requires 0 < id && 4 >= id",
        "requires id >= -2 && id > -3",
        "requires id > 2 requires id > 0",
        "requires list.len(xs) < 0",
        "requires text.len(name) >= -1",
        "requires list.len(xs) > 9223372036854775807",
        "requires list.len(xs) < 0 && list.len(xs) >= 1",
        "requires id < 3 requires id < 5",
    ] {
        let (src, s) = schema(contract);
        let validator = jsonschema::validator_for(&s).unwrap();
        let items = check_source(&src).0.unwrap();
        let tool = tools(&items).next().unwrap();
        for id in -4..7 {
            for name in ["", "ab", "é猫🙂", "abcdefghijklmnopqrstu"] {
                for xs in [json!([]), json!([1]), json!([1, 2, 3])] {
                    let input = json!({"id": id, "other": 0, "name": name, "xs": xs});
                    assert_eq!(validator.is_valid(&input), call_tool(&src, &items, tool, &input.to_string()).result.is_ok(), "{contract}: {input}");
                }
            }
        }
    }
    let (_, s) = schema("requires text.len(name) >= 3 && text.len(name) <= 20");
    assert_eq!(s["properties"]["name"], json!({"type": "string", "minLength": 3, "maxLength": 20}));
}

#[test]
fn unsupported_contracts_leave_schema_unchanged() {
    let (_, base) = schema("");
    for contract in ["requires id > other", "requires positive(id)", "requires id > 0 || other > 0"] {
        assert_eq!(schema(contract).1, base);
    }
}

#[test]
fn conjunction_keeps_supported_conditions() {
    let (_, s) = schema("requires id > 0 && positive(other)");
    assert_eq!(s["properties"]["id"], json!({"type": "integer", "exclusiveMinimum": 0}));
    assert_eq!(s["properties"]["other"], json!({"type": "integer"}));
}
