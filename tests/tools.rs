//! `tool` items: static checks, JSON Schema derivation, and the decode/run/encode path
//! behind `tato call`. Schemas are validated with an independent JSON Schema implementation.

use serde_json::{json, Value as Json};
use std::path::PathBuf;
use std::process::Command;
use tato::{call_tool, check_source, tool_schemas, tools, ToolResult};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn codes(src: &str) -> Vec<&'static str> {
    check_source(src).1.iter().map(|d| d.code).collect()
}

const ORDERS: &str = "examples/tools/orders.tato";

#[test]
fn orders_example_checks_and_its_tests_pass() {
    let (c, out, _) = tato(&["test", ORDERS]);
    assert_eq!(c, 0, "{}", out);
    assert!(out.contains("2 passed; 0 failed"));
}

#[test]
fn schema_matches_snapshot() {
    let (c, out, _) = tato(&["schema", ORDERS]);
    assert_eq!(c, 0);
    let snap = root().join("tests/schema/orders.json");
    if std::env::var("UPDATE_GOLDEN").is_ok() {
        std::fs::write(&snap, &out).unwrap();
    }
    assert_eq!(out, std::fs::read_to_string(snap).unwrap());
}

#[test]
fn schema_shape() {
    let src = std::fs::read_to_string(root().join(ORDERS)).unwrap();
    let items = check_source(&src).0.unwrap();
    let s = tool_schemas(&items);
    let by_name = |n: &str| s["tools"].as_array().unwrap().iter().find(|t| t["name"] == n).unwrap().clone();

    let lookup = by_name("lookup_order");
    assert_eq!(lookup["description"], "Look up an order by id. Read-only.");
    assert_eq!(lookup["inputSchema"]["required"], json!(["id"]));
    assert_eq!(lookup["annotations"]["readOnlyHint"], true);
    // Ok type is a record, so there is an outputSchema; `note: Option<Text>` is not required.
    assert_eq!(lookup["outputSchema"]["required"], json!(["id", "customer", "lines", "status"]));
    assert_eq!(lookup["outputSchema"]["$defs"]["Shipment"]["enum"], json!(["Placed", "Packed", "Shipped", "Delivered", "Returned"]));

    let quote = by_name("quote_refund");
    assert_eq!(
        quote["description"],
        "Quote a refund for some lines of an order at a unit price in cents.\nRefunds over 50000 cents are refused so that a human handles them."
    );
    assert!(quote["inputSchema"]["$defs"]["Order"].is_object());

    let note = by_name("add_note");
    assert!(note.get("outputSchema").is_none(), "Unit result has no object schema");
    assert!(note.get("annotations").is_none(), "an effectful tool makes no read-only claim");
}

#[test]
fn call_round_trips_a_record_between_tools() {
    let (c, order, _) = tato(&["call", ORDERS, "lookup_order", r#"{"id": 1001}"#]);
    assert_eq!(c, 0);
    let order: Json = serde_json::from_str(&order).unwrap();
    assert_eq!(order["status"], "Delivered");
    assert_eq!(order["note"], Json::Null);
    let input = json!({"order": order, "lines": [{"sku": "MUG", "qty": 2}], "unit_cents": 900}).to_string();
    let (c, out, _) = tato(&["call", ORDERS, "quote_refund", &input]);
    assert_eq!((c, out.trim()), (0, r#"{"cents":1800,"order_id":1001}"#));
}

#[test]
fn call_err_and_contract_failures() {
    let (c, out, err) = tato(&["call", ORDERS, "lookup_order", r#"{"id": 7}"#]);
    assert_eq!((c, out.trim()), (1, r#""no order 7""#));
    assert!(err.contains("returned Err"));

    let (c, _, err) = tato(&["call", ORDERS, "lookup_order", r#"{"id": 0}"#]);
    assert_eq!(c, 1);
    assert!(err.contains("error[E0403]"), "{}", err);

    let order = r#"{"id":1,"customer":"c","lines":[],"status":"Packed"}"#;
    let (c, out, _) = tato(&["call", ORDERS, "quote_refund", &format!(r#"{{"order":{},"lines":[{{"sku":"A","qty":1}}],"unit_cents":5}}"#, order)]);
    assert_eq!((c, out.trim()), (1, r#"{"NotDelivered":"Packed"}"#));
}

#[test]
fn call_effect_output_stays_off_stdout() {
    let (c, out, err) = tato(&["call", ORDERS, "add_note", r#"{"order_id": 1001, "note": "rang back"}"#]);
    assert_eq!((c, out.as_str()), (0, "null\n"));
    assert!(err.contains("[net.post stub] would POST \"rang back\""));
}

#[test]
fn call_rejects_bad_input_with_a_json_path() {
    let cases = [
        (r#"{"id": "1001"}"#, "at `$.id`: expected Int"),
        (r#"{"id": 1.5}"#, "at `$.id`: expected Int"),
        (r#"{}"#, "missing parameter `id`"),
        (r#"{"id": 1, "verbose": true}"#, "takes no parameter `verbose`"),
        (r#"[1001]"#, "expected an object of named arguments"),
        (r#"{"id": "#, "not valid JSON"),
    ];
    for (input, want) in cases {
        let (c, out, _) = tato(&["call", ORDERS, "lookup_order", input, "--json"]);
        assert_eq!(c, 1, "{}", input);
        let d: Json = serde_json::from_str(out.lines().next().unwrap()).unwrap();
        assert_eq!(d["code"], "E0703");
        assert!(d["message"].as_str().unwrap().contains(want), "{}: {}", input, d["message"]);
    }
    let bad_line = r#"{"order":{"id":1,"customer":"c","lines":[],"status":"Delivered"},"lines":[{"sku":"A","qty":1},{"sku":"B","qty":"two"}],"unit_cents":5}"#;
    let (_, _, err) = tato(&["call", ORDERS, "quote_refund", bad_line]);
    assert!(err.contains("at `$.lines[1].qty`: expected Int"), "{}", err);
    let bad_state = r#"{"order":{"id":1,"customer":"c","lines":[],"status":"Lost"},"lines":[],"unit_cents":5}"#;
    let (_, _, err) = tato(&["call", ORDERS, "quote_refund", bad_state]);
    assert!(err.contains("at `$.order.status`: expected a `Shipment` state"), "{}", err);
}

#[test]
fn call_usage_errors() {
    let (c, _, err) = tato(&["call", ORDERS, "drop_tables"]);
    assert_eq!(c, 2);
    assert!(err.contains("lookup_order, quote_refund, add_note"));
    let (c, _, _) = tato(&["call", "tests/golden/type_mismatch.tato", "f"]);
    assert_eq!(c, 1, "a file that does not check is not callable");
}

/// Every shape of type, through one tool that echoes its input.
const SINK: &str = r#"
machine Light {
  states Red, Green
  initial Red
  final Green
  on go: Red -> Green
}
type Shape = Dot | Circle(Int) | Rect(Int, Int)
type Tree = Leaf(Int) | Node(Tree, Tree)
type Thing = { name: Text, tags: List<Text>, shape: Shape, light: Light, maybe: Option<Int>, outcome: Result<Int, Text>, tree: Tree, flag: Bool, nothing: Unit }
/// Echo a thing back.
tool echo(thing: Thing, extra: Option<Shape>) -> Thing { thing }
"#;

fn base() -> Json {
    json!({"name": "n", "tags": ["a", "b"], "shape": {"Rect": [1, 2]}, "light": "Green", "maybe": 3,
           "outcome": {"Ok": 1}, "tree": {"Node": [{"Leaf": 1}, {"Node": [{"Leaf": 2}, {"Leaf": 3}]}]}, "flag": true, "nothing": null})
}

fn with(field: &str, v: Json) -> Json {
    let mut b = base();
    b[field] = v;
    json!({ "thing": b })
}

#[test]
fn schema_and_decoder_agree() {
    let (items, d) = check_source(SINK);
    assert!(d.is_empty(), "{:?}", d);
    let items = items.unwrap();
    let desc = tool_schemas(&items)["tools"][0].clone();
    let input_schema = jsonschema::validator_for(&desc["inputSchema"]).expect("inputSchema is a valid JSON Schema");
    let output_schema = jsonschema::validator_for(&desc["outputSchema"]).expect("outputSchema is a valid JSON Schema");
    let echo = tools(&items).next().unwrap();

    let mut omitted = base();
    omitted.as_object_mut().unwrap().remove("maybe");
    let valid = [
        json!({"thing": base()}),
        json!({"thing": base(), "extra": "Dot"}),
        json!({"thing": base(), "extra": null}),
        json!({"thing": omitted}),
        with("shape", json!("Dot")),
        with("shape", json!({"Circle": 5})),
        with("outcome", json!({"Err": "boom"})),
        with("maybe", Json::Null),
        with("tags", json!([])),
    ];
    for input in &valid {
        assert!(input_schema.is_valid(input), "schema rejects valid input {}", input);
        let out = match call_tool(SINK, &items, echo, &input.to_string()).result {
            Ok(ToolResult::Ok(v)) => v,
            Ok(ToolResult::Err(e)) => panic!("echo returned Err({})", e),
            Err(d) => panic!("decoder rejects valid input {}: {}", input, d.message),
        };
        assert!(output_schema.is_valid(&out), "output {} does not match outputSchema", out);
        let mut want = input["thing"].clone();
        if want.get("maybe").is_none() {
            want["maybe"] = Json::Null;
        }
        assert_eq!(out, want, "round trip");
    }

    let invalid = [
        with("shape", json!({"Rect": [1]})),
        with("shape", json!({"Circle": [5]})),
        with("shape", json!("Circle")),
        with("shape", json!({"Square": 1})),
        with("shape", json!({"Circle": 1, "Dot": null})),
        with("light", json!("Blue")),
        with("outcome", json!({"Ok": 1, "Err": "x"})),
        with("outcome", json!(1)),
        with("tags", json!([1])),
        with("tree", json!({"Node": [{"Leaf": 1}]})),
        with("maybe", json!(1.5)),
        with("nothing", json!(0)),
        with("flag", json!("true")),
        with("colour", json!("red")),
        json!({}),
        json!({"thing": base(), "bogus": 1}),
        json!({"thing": base(), "extra": "Hexagon"}),
    ];
    for input in &invalid {
        assert!(!input_schema.is_valid(input), "schema accepts invalid input {}", input);
        match call_tool(SINK, &items, echo, &input.to_string()).result {
            Err(d) => assert_eq!(d.code, "E0703", "{}", input),
            Ok(_) => panic!("decoder accepts invalid input {}", input),
        }
    }
}

#[test]
fn recursive_type_schema_refers_to_itself() {
    let items = check_source(SINK).0.unwrap();
    let s = tool_schemas(&items);
    let tree = &s["tools"][0]["inputSchema"]["$defs"]["Tree"];
    assert!(tree.to_string().contains("#/$defs/Tree"));
}

#[test]
fn tool_needs_a_doc() {
    assert_eq!(codes("tool f(x: Int) -> Int { x }"), vec!["E0701"]);
    assert!(codes("/// Doubles.\ntool f(x: Int) -> Int { x * 2 }").is_empty());
}

#[test]
fn tool_types_must_have_one_json_form() {
    assert_eq!(codes("/// d\ntool f(x: Option<Option<Int>>) -> Int { 0 }"), vec!["E0702"]);
    assert_eq!(codes("/// d\ntool f(x: Int) -> Option<Unit> { None }"), vec!["E0702"]);
    // Reached through a record field and a variant payload.
    assert_eq!(codes("type R = { a: List<Option<Option<Int>>> }\n/// d\ntool f(r: R) -> Int { 0 }"), vec!["E0702"]);
    assert_eq!(codes("type S = A(Option<Unit>) | B\n/// d\ntool f() -> Result<Int, S> { Ok(0) }"), vec!["E0702"]);
    // Plain fns are not on the JSON boundary.
    assert!(codes("fn f(x: Option<Option<Int>>) -> Int { 0 }").is_empty());
}

#[test]
fn tools_are_ordinary_functions_inside_tato() {
    let src = "/// Doubles.\ntool double(x: Int) -> Int { x * 2 }\nfn quad(x: Int) -> Int { double(double(x)) }\ntest \"t\" { assert(quad(3) == 12) }";
    let items = check_source(src).0.unwrap();
    assert!(tato::run_tests(src, &items)[0].result.is_ok());
    assert!(tato::view::render(src, &items, false).contains("tool double(x: Int) -> Int  [pure]"));
}

#[test]
fn collection_tool_boundaries() {
    let path = "examples/collections.tato";
    let table = json!({"z":1,"a":2});
    let (code, out, err) = tato(&["call", path, "counts", &json!({"table":table}).to_string()]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(serde_json::from_str::<Json>(&out).unwrap(), table);
    let (code, out, err) = tato(&["call", path, "members", r#"{"groups":{"-2":["z","a"]}}"#]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(serde_json::from_str::<Json>(&out).unwrap(), json!({"-2":["a","z"]}));
    for input in [r#"{"groups":{"01":[]}}"#, r#"{"groups":{"1":["a","a"]}}"#] {
        assert_ne!(tato(&["call", path, "members", input]).0, 0);
    }
}

#[test]
fn collection_type_errors() {
    for src in [
        "fn f(m: Map<Bool, Int>) -> Int { 1 }",
        "fn f() -> Int { map.len(map.put(map.empty(), true, 1)) }",
        "fn f() -> Bool { set.has(set.add(set.empty(), 1), false) }",
        "fn f() -> List<Int> { list.concat([1], [true]) }",
        "fn f() -> List<Int> { list.sort_by_key([1], \"name\") }",
        "fn f() -> Int { list.sum([true]) }",
        "fn f() -> Map<Int, Int> { map.from_list(list.zip([true], [1])) }",
        "fn f() -> List<List<Int>> { list.sort([[1]]) }",
    ] {
        assert!(codes(src).iter().any(|c| matches!(*c, "E0201" | "E0206")), "{src}");
    }
}
