//! `tato bind`: Rust <-> tato type conversion, unsupported type diagnostics, and the CLI.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tato::ast::TypeExpr;
use tato::bind::{rust_to_tato, tato_to_rust, BindError};
use tato::diag::Span;
use tato::schema::Types;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tato-bind-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn ty(name: &str, args: Vec<TypeExpr>) -> TypeExpr {
    TypeExpr { name: name.into(), args, span: Span::default() }
}

fn fixture_tato() -> String {
    rust_to_tato(&root().join("tests/bind/orders.rs")).unwrap()
}

#[test]
fn fixture_generates_records_sums_options_results_lists_and_checks_clean() {
    let out = fixture_tato();
    assert!(out.contains("/// A line item on an order."), "{out}");
    assert!(out.contains("type Item = { sku: Text, qty: Int, discount: Option<Int> }"), "{out}");
    assert!(out.contains("type Order = { id: Int, items: List<Item>, note: Option<Text>, paid: Bool }"), "{out}");
    assert!(out.contains("type Status = Draft | Paid | Cancelled"), "{out}");
    assert!(out.contains("type Event = Pay(Int) | Ship(Item, Text) | Cancel"), "{out}");
    assert!(out.contains("/// Check out a cart."), "{out}");
    assert!(out.contains("extern fn checkout(order: Order, events: List<Event>) -> Result<Order, Text>"), "{out}");
    assert!(out.contains("extern fn lookup(id: Int) -> Option<Item>"), "{out}");
    let (items, diags) = tato::check_source(&out);
    assert!(diags.is_empty(), "generated tato: {:?}\n{}", diags, out);
    let items = items.unwrap();
    // Generated declarations can be called from ordinary tato code and check clean.
    let program = format!("{}\nfn use_it(o: Order, es: List<Event>) -> Result<Order, Text> {{ checkout(o, es) }}\n", out);
    let (_, diags) = tato::check_source(&program);
    assert!(diags.is_empty(), "{:?}", diags);
    assert!(items.iter().any(|it| matches!(it, tato::ast::Item::Extern(f) if f.name == "checkout")));
}

#[test]
fn generated_declarations_decode_fixture_values() {
    let out = fixture_tato();
    let (items, diags) = tato::check_source(&out);
    assert!(diags.is_empty(), "{:?}", diags);
    let items = items.unwrap();
    let types = Types::new(&items);
    let fixture: serde_json::Value = serde_json::from_str(&fs::read_to_string(root().join("tests/bind/orders.json")).unwrap()).unwrap();

    let order = types.decode(&ty("Order", vec![]), &fixture["order"], "$.order").unwrap();
    let encoded = tato::schema::encode(&order);
    assert_eq!(encoded["id"], 7);
    assert_eq!(encoded["items"][0]["sku"], "tea");
    assert_eq!(encoded["items"][1]["qty"], 1);
    assert_eq!(encoded["paid"], true);
    // An omitted Option field decodes as None and encodes as null.
    assert!(encoded["note"].is_null(), "{}", encoded);

    let status = types.decode(&ty("Status", vec![]), &fixture["status"], "$.status").unwrap();
    assert_eq!(tato::schema::encode(&status), serde_json::json!("Paid"));

    let event = types.decode(&ty("Event", vec![]), &fixture["event"], "$.event").unwrap();
    assert_eq!(tato::schema::encode(&event), fixture["event"]);

    let result = types.decode(&ty("Result", vec![ty("Order", vec![]), ty("Text", vec![])]), &fixture["result"], "$.result").unwrap();
    let encoded = tato::schema::encode(&result);
    assert_eq!(encoded, fixture["result"], "{encoded}");

    let lookup = types.decode(&ty("Option", vec![ty("Item", vec![])]), &fixture["lookup"], "$.lookup").unwrap();
    assert_eq!(tato::schema::encode(&lookup), serde_json::Value::Null);

    // A wrong nested type names its JSON path instead of silently coercing.
    let bad = serde_json::json!({"id": "seven", "items": [], "paid": true});
    let err = types.decode(&ty("Order", vec![]), &bad, "$.order").unwrap_err();
    assert!(err.contains("$.order.id"), "{err}");
}

#[test]
fn tato_types_generate_rust_with_serde_derives_and_round_trip_shape() {
    let tato_src = fixture_tato();
    let rust = tato_to_rust(&tato_src, "orders.tato").unwrap();
    syn::parse_file(&rust).unwrap_or_else(|e| panic!("generated Rust did not parse: {e}\n{rust}"));

    assert!(rust.contains("use serde::{Deserialize, Serialize};"), "{rust}");
    assert_eq!(rust.matches("#[derive(Debug, Clone, Serialize, Deserialize)]").count(), 4, "{rust}");
    assert!(rust.contains("pub struct Item {\n    pub sku: String,\n    pub qty: i64,\n    #[serde(default)]\n    pub discount: Option<i64>,\n}"), "{rust}");
    assert!(
        rust.contains(
            "pub struct Order {\n    pub id: i64,\n    pub items: Vec<Item>,\n    #[serde(default)]\n    pub note: Option<String>,\n    pub paid: bool,\n}"
        ),
        "{rust}"
    );
    assert!(rust.contains("pub enum Status {\n    Draft,\n    Paid,\n    Cancelled,\n}"), "{rust}");
    assert!(rust.contains("pub enum Event {\n    Pay(i64),\n    Ship(Item, String),\n    Cancel,\n}"), "{rust}");

    // Result fields survive the reverse direction.
    let with_result = "type Item = { sku: Text }\ntype Reply = { ok: Bool, value: Result<Int, Text>, rows: List<Item> }\n";
    let rust = tato_to_rust(with_result, "reply.tato").unwrap();
    syn::parse_file(&rust).unwrap();
    assert!(rust.contains("pub value: Result<i64, String>,"), "{rust}");
    assert!(rust.contains("pub rows: Vec<Item>,"), "{rust}");

    // A broken tato file is reported with its location, not emitted.
    let errs = tato_to_rust("type T = { n: Nope }\n", "broken.tato").unwrap_err();
    assert_eq!((errs[0].file.as_str(), errs[0].line), ("broken.tato", 1), "{:?}", errs);
}

#[test]
fn unsupported_rust_types_are_errors_with_locations_and_never_text() {
    let dir = workdir("unsupported");
    let file = dir.join("bad.rs");
    let source = [
        "pub struct Keep { pub x: i64 }",
        "#[tato]",
        "pub struct Bad {",
        "    pub price: f64,",
        "    pub map: std::collections::HashMap<String, i64>,",
        "    pub other: Nope,",
        "}",
        "#[tato]",
        "pub fn f(x: f64) -> u32 { 0 }",
        "#[tato]",
        "pub fn g(ok: i64, bad: &mut String) -> i64 { ok }",
    ]
    .join("\n");
    fs::write(&file, source).unwrap();
    let errs = rust_to_tato(&file).unwrap_err();
    let texts: Vec<String> = errs.iter().map(|e| e.to_string()).collect();
    let find = |contains: &str| -> &BindError {
        errs.iter().find(|e| e.message.contains(contains)).unwrap_or_else(|| panic!("no error with {contains:?} in {texts:?}"))
    };
    let price = find("`f64`");
    assert_eq!((price.line, price.col), (4, 16), "{price}");
    assert!(price.message.contains("unsupported Rust type"), "{price}");
    let map = find("HashMap");
    assert_eq!(map.line, 5);
    assert!(map.message.contains("unsupported Rust type"), "{map}");
    let other = find("Nope");
    assert_eq!(other.line, 6);
    assert!(other.message.contains("unknown Rust type"), "{other}");
    let ret = find("`u32`");
    assert_eq!(ret.line, 9);
    assert!(ret.message.contains("unsupported Rust type"), "{ret}");
    let reference = find("& mut String");
    assert_eq!(reference.line, 11);
    assert!(reference.message.contains("unsupported Rust type"), "{reference}");
    for e in &errs {
        assert!(e.col > 0, "{e}");
        assert!(!e.message.contains("Text"), "unsupported type must not map to Text: {e}");
    }

    // Unknown types in an annotated struct are reported too, not emitted.
    assert!(errs.iter().any(|e| e.file.ends_with("bad.rs")));
}

#[test]
fn crate_directory_walks_rust_sources_in_order() {
    let dir = workdir("crate");
    fs::create_dir_all(dir.join("src/model")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n").unwrap();
    fs::write(dir.join("src/lib.rs"), "mod model;\n#[tato]\npub fn ping(id: i64) -> bool { id > 0 }\n").unwrap();
    fs::write(dir.join("src/model/mod.rs"), "#[tato::export]\npub struct User { pub name: String, pub tags: Vec<String> }\n").unwrap();
    fs::write(dir.join("src/model/extra.rs"), "#[tato]\npub enum Role { Admin, Guest }\n").unwrap();
    let out = rust_to_tato(&dir).unwrap();
    assert!(out.contains("type User = { name: Text, tags: List<Text> }"), "{out}");
    assert!(out.contains("type Role = Admin | Guest"), "{out}");
    assert!(out.contains("extern fn ping(id: Int) -> Bool"), "{out}");
    // src/lib.rs sorts before src/model/*, and the model files sort in path order.
    assert!(out.find("extern fn ping").unwrap() > out.find("type User").unwrap());
    let (_, diags) = tato::check_source(&out);
    assert!(diags.is_empty(), "{:?}", diags);
}

#[test]
fn cli_bind_reads_stdout_out_file_and_reports_errors() {
    let (c, out, err) = tato(&["bind", "rust", "tests/bind/orders.rs"]);
    assert_eq!((c, err.as_str()), (0, ""));
    assert!(out.contains("type Order =") && out.contains("extern fn checkout("), "{out}");

    let dir = workdir("cli");
    let out_file = dir.join("orders.tato");
    let (c, stdout, err) = tato(&["bind", "rust", "tests/bind/orders.rs", "--out", out_file.to_str().unwrap()]);
    assert_eq!((c, stdout.as_str(), err.as_str()), (0, "", ""));
    let written = fs::read_to_string(&out_file).unwrap();
    assert_eq!(written, out);
    let (c, _, err) = tato(&["check", out_file.to_str().unwrap()]);
    assert_eq!(c, 0, "{err}");

    let (c, rust, err) = tato(&["bind", "--to", "rust", out_file.to_str().unwrap()]);
    assert_eq!((c, err.as_str()), (0, ""));
    assert!(rust.contains("pub struct Order {") && rust.contains("Serialize, Deserialize"), "{rust}");
    syn::parse_file(&rust).unwrap();

    let bad = dir.join("bad.rs");
    fs::write(&bad, "#[tato]\npub fn f(x: f64) -> i64 { 0 }\n").unwrap();
    let (c, stdout, err) = tato(&["bind", "rust", bad.to_str().unwrap()]);
    assert_eq!(c, 1);
    assert!(stdout.is_empty(), "{stdout}");
    assert!(err.contains("bad.rs:2:13: unsupported Rust type `f64`"), "{err}");

    let (c, _, err) = tato(&["bind"]);
    assert_eq!(c, 2);
    assert!(err.contains("usage: tato bind rust"), "{err}");
    let (c, _, _) = tato(&["bind", "--to", "tato", "x.tato"]);
    assert_eq!(c, 2);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn extern_declarations_participate_in_effects() {
    let src = "extern fn fetch(id: Int) -> Int uses {net}\nfn local(id: Int) -> Int { fetch(id) }\n";
    let (_, diags) = tato::check_source(src);
    assert!(diags.iter().any(|d| d.code == "E0301"), "{:?}", diags);
    let view = tato::view::render(src, &tato::parser::parse(src).unwrap(), false);
    assert!(view.contains("extern fn fetch(id: Int) -> Int  [uses {net}]"), "{view}");
}

#[test]
fn rust_item_shapes_reject_unsupported_forms_with_locations() {
    let dir = workdir("shapes");
    let file = dir.join("shapes.rs");
    let source = [
        "#[tato]",
        "pub struct Generic<T> { pub x: T }",
        "#[tato]",
        "pub struct Empty;",
        "#[tato]",
        "pub enum Named { A { x: i64 } }",
        "#[tato]",
        "pub fn generic<T>(x: i64) -> i64 { x }",
    ]
    .join("\n");
    fs::write(&file, source).unwrap();
    let errs = rust_to_tato(&file).unwrap_err();
    let msgs: Vec<String> = errs.iter().map(|e| e.message.clone()).collect();
    assert!(msgs.iter().any(|m| m.contains("generic parameters")), "{msgs:?}");
    assert!(msgs.iter().any(|m| m.contains("named fields")), "{msgs:?}");
    assert_eq!(errs.iter().map(|e| e.line).collect::<Vec<_>>(), vec![2, 4, 6, 8], "{errs:?}");
    let _ = Path::new(".");
}
