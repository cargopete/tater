//! Rust plugin ABI: load the fixture `cdylib` in process, check its manifest against the tato
//! declarations, call it, and compare the record encoding with the interpreter's.
#![cfg(unix)]

use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use tato::check_source;
use tato::diag::Span;
use tato::interp::Value;
use tato::plugin::{ExternDecl, Plugin, PluginError, ABI_VERSION};
use tato::schema::{self, Types};
use tato::ToolResult;

const SRC: &str = r#"
type Status = New | Paid(Int)
type Order = { id: Int, total: Int, tags: List<Text>, status: Status }

/// Build an order.
tool make_order(id: Int, total: Int) -> Order {
  Order { id: id, total: total, tags: ["rush", "gift"], status: Paid(total / 2) }
}

fn double(x: Int) -> Int { x * 2 }

fn boom() -> Int { 0 }
"#;

#[cfg(target_os = "macos")]
const EXT: &str = "dylib";
#[cfg(not(target_os = "macos"))]
const EXT: &str = "so";

fn plugin_path(tag: &str, cfg: &[&str]) -> &'static Path {
    static GOOD: OnceLock<PathBuf> = OnceLock::new();
    static BAD: OnceLock<PathBuf> = OnceLock::new();
    let slot = if tag == "good" { &GOOD } else { &BAD };
    slot.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("test-plugins");
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join(format!("libtato_fixture_{}.{}", tag, EXT));
        let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
        let mut cmd = Command::new(rustc);
        cmd.args(["--edition=2021", "--crate-type=cdylib", "tests/fixtures/plugin.rs", "-o"]).arg(&out);
        for c in cfg {
            cmd.arg("--cfg").arg(c);
        }
        let o = cmd.output().expect("run rustc");
        assert!(o.status.success(), "rustc failed:\n{}", String::from_utf8_lossy(&o.stderr));
        out
    })
    .as_path()
}

fn parse(src: &str) -> (Vec<tato::ast::Item>, Vec<ExternDecl>) {
    let (items, diags) = check_source(src);
    assert!(diags.is_empty(), "{:?}", diags);
    let items = items.unwrap();
    let decls = items
        .iter()
        .filter_map(|it| match it {
            tato::ast::Item::Fn(f) if f.tool || f.name == "double" || f.name == "boom" => Some(ExternDecl::from_fn(f)),
            _ => None,
        })
        .collect();
    (items, decls)
}

#[test]
fn plugin_call_returns_the_interpreter_record_encoding() {
    let (items, decls) = parse(SRC);
    let types = Types::new(&items);
    let plugin = Plugin::load(plugin_path("good", &[]), &decls).expect("load plugin");
    assert_eq!(plugin.manifest().abi_version, ABI_VERSION);

    // The plugin's own record, decoded with the extern's declared return type.
    let v = plugin.call_value(&types, "make_order", &[Value::Int(7), Value::Int(4200)]).expect("call make_order");
    assert!(matches!(v, Value::Record(ref n, _) if n == "Order"), "{:?}", v);
    let from_plugin = schema::encode(&v);

    // The interpreter's encoding of the same record through a `tool`.
    let tool = tato::tools(&items).find(|f| f.name == "make_order").unwrap();
    let call = tato::call_tool(SRC, &items, tool, r#"{"id": 7, "total": 4200}"#);
    let ToolResult::Ok(from_interp) = call.result.expect("tool call") else { panic!("tool returned Err") };

    assert_eq!(from_plugin, from_interp);
    assert_eq!(from_plugin, json!({"id": 7, "total": 4200, "tags": ["rush", "gift"], "status": {"Paid": 2100}}));

    // The JSON-boundary entry gives the same encoding back.
    let via_json = plugin.call_json_typed(&types, &decls[0], &json!({"id": 7, "total": 4200})).unwrap();
    assert_eq!(via_json, from_interp);

    let doubled = plugin.call_value(&types, "double", &[Value::Int(21)]).unwrap();
    assert_eq!(doubled, Value::Int(42));
}

#[test]
fn a_plugin_built_for_another_abi_is_refused_naming_both_versions() {
    let (_, decls) = parse(SRC);
    let path = plugin_path("bad", &["bad_abi"]);
    let err = match Plugin::load(path, &decls) {
        Ok(_) => panic!("a plugin with ABI version 2 must not load"),
        Err(e) => e,
    };
    match &err {
        PluginError::AbiMismatch { expected, found, .. } => {
            assert_eq!((*expected, *found), (ABI_VERSION, 2));
        }
        other => panic!("expected AbiMismatch, got {:?}", other),
    }
    let msg = err.to_string();
    assert!(msg.contains(&format!("ABI version {}", ABI_VERSION)), "{}", msg);
    assert!(msg.contains("ABI version 2"), "{}", msg);
    assert!(msg.contains(path.to_str().unwrap()), "{}", msg);
}

#[test]
fn a_manifest_mismatch_is_a_diagnostic_not_a_crash() {
    let (_, decls) = parse(SRC);
    // Change the return type of `make_order` in the tato declarations to the plugin's other return type.
    let mut wrong = decls.clone();
    let bad = wrong.iter_mut().find(|d| d.name == "make_order").unwrap();
    bad.ret.name = "Int".to_string();
    bad.params.pop();

    let err = match Plugin::load(plugin_path("good", &[]), &wrong) {
        Ok(_) => panic!("a manifest that does not match the declarations must be refused"),
        Err(e) => e,
    };
    match &err {
        PluginError::ManifestMismatch { problems, .. } => {
            let all = problems.join("\n");
            assert!(all.contains("`make_order`"), "{}", all);
            assert!(all.contains("returns `Int` in tato but `Order` in the manifest"), "{}", all);
            assert!(all.contains("takes 1 parameter(s) in tato but the manifest lists 2"), "{}", all);
        }
        other => panic!("expected ManifestMismatch, got {:?}", other),
    }
    assert!(err.to_string().contains("manifest does not match"), "{}", err);
}

#[test]
fn a_plugin_panic_is_a_diagnostic_naming_the_extern() {
    let (items, decls) = parse(SRC);
    let types = Types::new(&items);
    let plugin = Plugin::load(plugin_path("good", &[]), &decls).unwrap();
    let err = plugin.call_value(&types, "boom", &[]).expect_err("boom panics");
    match &err {
        PluginError::Panic { name, message } => {
            assert_eq!(name, "boom");
            assert!(message.contains("boom went off"), "{}", message);
        }
        other => panic!("expected Panic, got {:?}", other),
    }
    let msg = err.to_string();
    assert!(msg.contains("`boom`") && msg.contains("panicked"), "{}", msg);
    let diag = err.to_diag(Span::default());
    assert_eq!(diag.code, "E0707");
    assert!(diag.message.contains("`boom`"), "{}", diag.message);

    // The plugin is still usable after a caught panic.
    assert_eq!(plugin.call_value(&types, "double", &[Value::Int(5)]).unwrap(), Value::Int(10));
}

#[test]
fn an_extern_missing_from_the_manifest_is_reported() {
    let (_, decls) = parse(SRC);
    let mut more = decls.clone();
    let mut f = match &tato::check_source("fn extra() -> Bool { true }").0.unwrap()[0] {
        tato::ast::Item::Fn(f) => f.clone(),
        _ => unreachable!(),
    };
    f.tool = false;
    more.push(ExternDecl::from_fn(&f));
    let err = match Plugin::load(plugin_path("good", &[]), &more) {
        Ok(_) => panic!("missing manifest function must be refused"),
        Err(e) => e,
    };
    assert!(err.to_string().contains("extern `extra` is not in the manifest"), "{}", err);
}

#[test]
fn call_rejects_undeclared_extern_and_wrong_arity() {
    let (items, decls) = parse(SRC);
    let types = Types::new(&items);
    let plugin = Plugin::load(plugin_path("good", &[]), &decls).unwrap();
    let err = plugin.call_value(&types, "nope", &[]).unwrap_err();
    assert!(matches!(err, PluginError::UnknownExtern { ref name } if name == "nope"), "{:?}", err);
    let err = plugin.call_value(&types, "double", &[]).unwrap_err();
    assert!(matches!(err, PluginError::Arity { expected: 1, found: 0, .. }), "{:?}", err);
}
