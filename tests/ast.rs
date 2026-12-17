use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::Command;
use tato::export::{ast, AST_VERSION};

fn examples(dir: &Path, visit: &impl Fn(&Path)) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            examples(&path, visit);
        } else if path.extension().is_some_and(|ext| ext == "tato") {
            visit(&path);
        }
    }
}

fn check_types(node: &Value, typed: bool) {
    if node["expression"] == true {
        assert_eq!(node["type"].is_string(), typed, "{}", node["kind"]);
    }
    if node["kind"] == "Call" {
        assert_eq!(node["effects"].is_array(), typed);
    }
    for child in node["children"].as_array().unwrap() {
        check_types(child, typed);
    }
}

#[test]
fn example_exports_match_versioned_goldens_and_schema() {
    let schema: Value = serde_json::from_str(include_str!("../docs/ast.schema.json")).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    examples(Path::new("examples"), &|path| {
        for typed in [false, true] {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_tato"));
            cmd.arg("ast").arg(path).arg("--json");
            if typed {
                cmd.arg("--typed");
            }
            let out = cmd.output().unwrap();
            assert!(out.status.success(), "{}: {}", path.display(), String::from_utf8_lossy(&out.stderr));
            let tree: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(tree["ast_version"], AST_VERSION);
            assert_eq!(tree["typed"], typed);
            validator.validate(&tree).unwrap();
            check_types(&tree, typed);
            if !typed {
                let snapshot = Path::new("tests/ast").join(format!("v{AST_VERSION}")).join(path.strip_prefix("examples").unwrap()).with_extension("tato.json");
                assert!(
                    out.stdout == fs::read(&snapshot).unwrap(),
                    "{} changed. Bump AST_VERSION for wire changes and add a new snapshot directory.",
                    snapshot.display()
                );
            }
        }
    });
}

#[test]
fn resolves_shadowed_bindings_and_effectful_calls() {
    let src = "fn emit(x: Int) -> Unit uses {io} { io.print(x) }\nfn main(x: Int) -> Unit uses {io} { let x = x + 1; emit(x) }";
    let (tree, errors) = ast(src, true);
    assert!(!errors);
    let functions = &tree["children"];
    let host = &functions[0]["children"][3]["children"][0];
    assert_eq!(host["effects"], json!(["io"]));
    assert_eq!(host["children"][0]["definition"], "builtin");
    let main = &functions[1]["children"];
    let body = &main[3]["children"];
    let init = &body[0]["children"][0];
    assert_eq!(init["type"], "Int");
    assert_eq!(init["children"][0]["definition"], main[0]["span"]);
    let call = &body[1];
    assert_eq!(call["type"], "Unit");
    assert_eq!(call["effects"], json!(["io"]));
    assert_eq!(call["children"][0]["definition"]["start"]["byte"], 3);
    assert_eq!(call["children"][1]["definition"], body[0]["span"]);
}

#[test]
fn retains_complete_items_and_marks_errors() {
    let (tree, errors) = ast("fn a() -> Int { 1 }\nfn bad( }\nfn b() -> Int { 2 }", true);
    assert!(errors);
    assert_eq!(tree["children"][0]["name"], "a");
    assert_eq!(tree["children"][1]["kind"], "Error");
    assert_eq!(tree["children"][2]["name"], "b");
    let (tree, errors) = ast("fn a() -> Text { \"é\" } 💥", false);
    assert!(errors);
    assert_eq!(tree["children"][0]["name"], "a");
    assert_eq!(tree["children"][1]["span"]["start"], json!({"line":1,"col":24,"byte":24}));
}

#[test]
fn typed_wire_contract_is_pinned_by_version() {
    let dir = Path::new("tests/ast").join(format!("v{AST_VERSION}"));
    let src = fs::read_to_string(dir.join("contract.tato")).unwrap();
    let expected = fs::read_to_string(dir.join("contract.json")).unwrap();
    let (tree, errors) = ast(&src, true);
    assert!(!errors);
    assert_eq!(tree.to_string(), expected.trim_end(), "Bump AST_VERSION before changing the typed wire format");
}

#[test]
fn record_fields_and_pattern_bindings_resolve_to_declarations() {
    let src = "type R = { x: Int }\nfn f(v: Option<Int>) -> Int { match v { Some(x) => R { x: x }.x, None => 0 } }";
    let (tree, errors) = ast(src, true);
    assert!(!errors);
    let field = &tree["children"][0]["children"][0]["span"];
    let arm = &tree["children"][1]["children"][2]["children"][0]["children"][1]["children"];
    assert_eq!(arm[1]["definition"], *field);
    let record = &arm[1]["children"][0];
    assert_eq!(record["field_definitions"][0], *field);
    assert_eq!(record["children"][0]["definition"], arm[0]["span"]);
    assert_eq!(arm[1]["type"], "Int");
}
