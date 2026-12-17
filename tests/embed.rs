//! Embedding API: every documented Rust library function, the C ABI (`ffi` feature), and the
//! C example in `examples/embed/` checked against `tato check --json`.

use std::path::PathBuf;
use std::process::Command;
use tato::{call_tool, check_json, check_source, fix_source, line_diff, run_tests, run_tests_with, tool_schemas, tools, ToolResult};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn file(name: &str) -> String {
    std::fs::read_to_string(root().join(name)).unwrap()
}

#[test]
fn check_source_and_check_json() {
    let src = "fn add(a: Int, b: Int) -> Int { a + b }";
    let (items, diags) = check_source(src);
    assert!(items.is_some());
    assert!(diags.is_empty());
    assert_eq!(check_json("ok.tato", src), "{\"summary\":{\"errors\":0,\"warnings\":0,\"ok\":true}}\n");

    let bad = file("tests/golden/shop.tato");
    let (_, diags) = check_source(&bad);
    assert!(!diags.is_empty());
    let (c, cli, _) = tato(&["check", "tests/golden/shop.tato", "--json"]);
    assert_eq!(c, 1);
    assert_eq!(check_json("shop.tato", &bad), cli);
}

#[test]
fn fix_source_and_line_diff() {
    let broken = file("tests/golden/shop.tato");
    let (fixed, edits) = fix_source(&broken);
    assert!(edits > 0);
    assert!(check_source(&fixed).1.len() < check_source(&broken).1.len(), "safe fixes removed nothing");
    let diff = line_diff("shop.tato", &broken, &fixed);
    assert!(diff.starts_with("--- shop.tato\n+++ shop.tato (fixed)\n"));
    assert!(diff.contains("@@ line "));
}

#[test]
fn run_tests_and_run_tests_with() {
    let src = file("examples/tools/orders.tato");
    let items = check_source(&src).0.unwrap();
    let results = run_tests(&src, &items);
    assert_eq!(results.len(), 2);
    assert!(results.iter().all(|r| r.result.is_ok()), "{:?}", results.iter().map(|r| &r.name).collect::<Vec<_>>());

    let results = run_tests_with(&src, &items, None);
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].name, "a delivered order gets a refund quote");
    assert!(results.iter().all(|r| r.result.is_ok()));
}

#[test]
fn tools_tool_schemas_and_call_tool() {
    let src = file("examples/tools/orders.tato");
    let items = check_source(&src).0.unwrap();
    let names: Vec<&str> = tools(&items).map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["lookup_order", "quote_refund", "add_note"]);

    let schemas = tool_schemas(&items);
    let listed: Vec<&str> = schemas["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(listed, names);

    let lookup = tools(&items).next().unwrap();
    let call = call_tool(&src, &items, lookup, r#"{"id": 1001}"#);
    assert!(call.output.is_empty());
    match call.result.unwrap() {
        ToolResult::Ok(v) => assert_eq!(v["status"], "Delivered"),
        ToolResult::Err(v) => panic!("unexpected tool error: {}", v),
    }

    let err = call_tool(&src, &items, lookup, r#"{"id": "1001"}"#);
    assert_eq!(err.result.err().unwrap().code, "E0703");
}

#[cfg(feature = "ffi")]
mod ffi {
    use super::*;
    use std::ffi::{CStr, CString};
    use std::os::raw::c_char;

    fn check(src: &str) -> String {
        let c = CString::new(src).unwrap();
        let out = unsafe { tato::ffi::tato_check_json(c.as_ptr()) };
        assert!(!out.is_null());
        let s = unsafe { CStr::from_ptr(out) }.to_str().unwrap().to_string();
        unsafe { tato::ffi::tato_free(out) };
        s
    }

    #[test]
    fn c_abi_check_json_matches_rust_and_cli() {
        let shop = file("tests/golden/shop.tato");
        assert_eq!(check(&shop), check_json("<embedded>", &shop));

        let name = CString::new("shop.tato").unwrap();
        let src = CString::new(shop.as_str()).unwrap();
        let out = unsafe { tato::ffi::tato_check_json_file(name.as_ptr(), src.as_ptr()) };
        assert!(!out.is_null());
        let got = unsafe { CStr::from_ptr(out) }.to_str().unwrap().to_string();
        unsafe { tato::ffi::tato_free(out) };
        let (c, cli, _) = tato(&["check", "tests/golden/shop.tato", "--json"]);
        assert_eq!(c, 1);
        assert_eq!(got, cli);

        let ok = file("examples/shop.tato");
        assert_eq!(check(&ok), "{\"summary\":{\"errors\":0,\"warnings\":0,\"ok\":true}}\n");
    }

    #[test]
    fn c_abi_rejects_bad_input_and_frees_safely() {
        let null: *const c_char = std::ptr::null();
        assert!(unsafe { tato::ffi::tato_check_json(null) }.is_null());
        assert!(unsafe { tato::ffi::tato_check_json_file(null, null) }.is_null());
        let bad = [0xffu8, 0];
        assert!(unsafe { tato::ffi::tato_check_json(bad.as_ptr() as *const c_char) }.is_null());
        unsafe { tato::ffi::tato_free(std::ptr::null_mut()) };

        let p = tato::ffi::tato_alloc(4);
        assert!(!p.is_null());
        unsafe {
            *p = b'f';
            *p.add(1) = b'x';
            *p.add(2) = b'(';
            *p.add(3) = 0;
        }
        let out = unsafe { tato::ffi::tato_check_json(p as *const c_char) };
        assert!(!out.is_null());
        assert!(unsafe { CStr::from_ptr(out) }.to_str().unwrap().contains("\"ok\":false"));
        unsafe { tato::ffi::tato_free(out) };
        unsafe { tato::ffi::tato_dealloc(p, 4) };
        assert!(tato::ffi::tato_alloc(0).is_null());
    }

    #[test]
    fn c_example_matches_tato_check_json() {
        let target = match std::env::var_os("CARGO_TARGET_DIR") {
            Some(d) => PathBuf::from(d),
            None => root().join("target"),
        };
        let lib = target.join("debug").join("libtato.a");
        if !lib.exists() {
            let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
            let status =
                Command::new(cargo).args(["build", "--locked", "--features", "ffi", "--lib"]).current_dir(root()).status().expect("failed to run cargo");
            assert!(status.success(), "cargo build --features ffi --lib failed");
        }
        assert!(lib.exists(), "missing {}", lib.display());
        let bin = std::env::temp_dir().join(format!("tato-embed-check-{}", std::process::id()));
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
        let status = Command::new(cc)
            .args(["-I", "examples/embed", "examples/embed/check.c"])
            .arg(&lib)
            .args(["-lpthread", "-ldl", "-lm", "-o"])
            .arg(&bin)
            .current_dir(root())
            .status()
            .expect("failed to run the C compiler");
        assert!(status.success(), "C example did not compile");

        for (path, name) in [("tests/golden/shop.tato", "shop.tato"), ("examples/shop.tato", "shop.tato")] {
            let src = file(path);
            let (c, want, _) = tato(&["check", path, "--json"]);
            let out = Command::new(&bin).arg(root().join(path)).output().unwrap();
            let got = String::from_utf8(out.stdout).unwrap();
            assert_eq!(out.status.code().unwrap_or(-1), c, "exit code for {}", path);
            assert_eq!(got, want, "NDJSON for {}", path);
            assert_eq!(got, check_json(name, &src));
        }
        let _ = std::fs::remove_file(&bin);
    }
}
