//! `opaque type`: a distinct type with a checked constructor, `.value` to get the base back, and the same
//! check at the JSON boundary.

use serde_json::json;
use std::process::Command;
use tato::{call_tool, check_source, tools, ToolResult};

const PRELUDE: &str = "opaque type AccountId = Int\nopaque type Percent = Int where self >= 0 && self <= 100\n";

fn diags(body: &str) -> Vec<(&'static str, String)> {
    check_source(&format!("{}{}", PRELUDE, body)).1.iter().map(|d| (d.code, d.message.clone())).collect()
}

fn run(body: &str) -> String {
    let src = format!("{}{}", PRELUDE, body);
    let (items, ds) = check_source(&src);
    let items = items.unwrap();
    assert!(ds.is_empty(), "{:?}", ds.iter().map(|d| &d.message).collect::<Vec<_>>());
    let mut it = tato::interp::Interp::new(&src, &items);
    it.run_main().unwrap_or_else(|d| panic!("{}", d.message));
    it.output.join("\n")
}

#[test]
fn mixing_types_names_both() {
    let d = diags("fn f(a: AccountId, p: Percent) -> Int { a.value + p.value }\nfn g(a: AccountId, p: Percent) -> Int { f(p, a) }\n");
    let msgs: Vec<&str> = d.iter().map(|d| d.1.as_str()).collect();
    assert!(d.iter().all(|d| d.0 == "E0201"), "{:?}", d);
    assert!(msgs.iter().any(|m| m.contains("expects `AccountId`, found `Percent`")), "{:?}", msgs);
    assert!(msgs.iter().any(|m| m.contains("expects `Percent`, found `AccountId`")), "{:?}", msgs);
}

#[test]
fn not_interchangeable_with_the_base() {
    let d = diags("fn f(a: AccountId) -> Int { a }\nfn g() -> AccountId { 5 }\nfn h(a: AccountId) -> Int { a + 1 }\n");
    assert_eq!(d.iter().filter(|d| d.0 == "E0201").count(), 3, "{:?}", d);
    assert!(d[0].1.contains("`Int`") && d[0].1.contains("`AccountId`"), "{:?}", d);
}

#[test]
fn no_other_way_to_build_one() {
    // A record literal, a bare literal and a wrong-typed constructor argument are all errors.
    let d = diags("type R = { p: Percent }\nfn f() -> R { R { p: 5 } }\nfn g() -> Percent { 5 }\nfn h(a: AccountId) -> Result<Percent, Text> { Percent(a) }\n");
    assert_eq!(d.iter().filter(|d| d.0 == "E0201").count(), 3, "{:?}", d);
}

#[test]
fn constructor_type_depends_on_where() {
    assert!(diags("fn f() -> AccountId { AccountId(1) }\nfn g() -> Result<Percent, Text> { Percent(1) }\n").is_empty());
    let d = diags("fn f() -> Percent { Percent(1) }\n");
    assert_eq!(d.len(), 1, "{:?}", d);
    assert!(d[0].1.contains("Result<Percent, Text>"), "{:?}", d);
}

#[test]
fn value_gives_the_base_back() {
    assert!(diags("fn f(p: Percent) -> Int { p.value }\n").is_empty());
    let d = diags("fn f(p: Percent) -> Int { p.other }\n");
    assert_eq!(d.iter().map(|d| d.0).collect::<Vec<_>>(), ["E0206"]);
}

#[test]
fn where_is_pure_and_boolean() {
    let d = check_source("fn noisy() -> Bool uses { io } { io.print(\"x\"); true }\nopaque type A = Int where noisy()\n").1;
    assert_eq!(d.iter().map(|d| d.code).collect::<Vec<_>>(), ["E0402"]);
    let d = check_source("opaque type A = Int where self + 1\n").1;
    assert_eq!(d.iter().map(|d| d.code).collect::<Vec<_>>(), ["E0401"]);
}

#[test]
fn constructor_checks_where_once_at_runtime() {
    let out = run("fn main() -> Unit uses { io } {\n  match Percent(150) {\n    Ok(_) => io.print(\"accepted\"),\n    Err(why) => io.print(why)\n  };\n  match Percent(40) {\n    Ok(p) => io.print(p.value),\n    Err(why) => io.print(why)\n  };\n  io.print(AccountId(7) == AccountId(7))\n}\n");
    assert_eq!(out, "150 is not a valid Percent: `where self >= 0 && self <= 100` failed\n40\ntrue");
}

const TOOL: &str = "opaque type Percent = Int where self >= 0 && self <= 100
opaque type AccountId = Int
type Order = { id: AccountId, discount: Percent }
/// Discount of an order.
tool discount(o: Order, extra: List<Percent>) -> Result<Int, Text> { Ok(o.discount.value) }
";

fn call(input: &str) -> Result<serde_json::Value, String> {
    let (items, ds) = check_source(TOOL);
    let items = items.unwrap();
    assert!(ds.is_empty(), "{:?}", ds.iter().map(|d| &d.message).collect::<Vec<_>>());
    let tool = tools(&items).next().unwrap();
    match call_tool(TOOL, &items, tool, input).result {
        Ok(ToolResult::Ok(v)) => Ok(v),
        Ok(ToolResult::Err(v)) => Err(v.to_string()),
        Err(d) => Err(d.message),
    }
}

#[test]
fn json_boundary_runs_the_constructor_and_names_the_path() {
    assert_eq!(call(r#"{"o": {"id": 1, "discount": 15}, "extra": [1, 2]}"#), Ok(json!(15)));
    let e = call(r#"{"o": {"id": 1, "discount": 15}, "extra": [1, 101]}"#).unwrap_err();
    assert!(e.contains("at `$.extra[1]`") && e.contains("101 is not a valid Percent"), "{}", e);
    let e = call(r#"{"o": {"id": 1, "discount": -3}, "extra": []}"#).unwrap_err();
    assert!(e.contains("at `$.o.discount`") && e.contains("-3 is not a valid Percent"), "{}", e);
    let e = call(r#"{"o": {"id": "x", "discount": 3}, "extra": []}"#).unwrap_err();
    assert!(e.contains("at `$.o.id`") && e.contains("expected Int"), "{}", e);
}

#[test]
fn example_runs() {
    let out = Command::new(env!("CARGO_BIN_EXE_tato")).args(["run", "examples/transfer.tato"]).current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap();
    let out = String::from_utf8_lossy(&out.stdout);
    assert!(out.contains("move 2500 cents from 7 to 9") && out.contains("-5 is not a valid Cents"), "{}", out);
}
