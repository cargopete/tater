use tato::{content::hashes, parser::parse};

fn hash(src: &str) -> Vec<String> {
    hashes(&parse(src).unwrap())
}

#[test]
fn formatting_docs_and_order_do_not_change_identity() {
    let a = hash("fn f() -> Int { 1 } fn g() -> Int { f() }");
    let b = hash("/// docs\nfn g() -> Int { f() }\nfn f() -> Int {\n 1\n}");
    assert_eq!(a, vec![b[1].clone(), b[0].clone()]);
}

#[test]
fn edits_invalidate_dependents_only() {
    let a = hash("fn f() -> Int { 1 } fn g() -> Int { f() } fn h() -> Int { 3 }");
    let b = hash("fn f() -> Int { 2 } fn g() -> Int { f() } fn h() -> Int { 3 }");
    assert_ne!(a[0], b[0]);
    assert_ne!(a[1], b[1]);
    assert_eq!(a[2], b[2]);
}

#[test]
fn recursion_has_stable_identity() {
    let a = hash("fn f() -> Int { g() } fn g() -> Int { f() }");
    let b = hash("fn g() -> Int { f() } fn f() -> Int { g() }");
    assert_eq!(a[0], b[1]);
}

#[test]
fn cached_calls_keep_current_diagnostic_spans() {
    let valid = "fn leaf() -> Unit uses {io} { io.print(1) } fn caller() -> Unit uses {io} { leaf() }";
    assert!(tato::check_source(valid).1.is_empty());
    assert!(tato::check_source(valid).1.is_empty());
    let invalid = valid.replace("caller() -> Unit uses {io}", "caller() -> Unit");
    assert!(!tato::check_source(&invalid).1.is_empty());
    let invalid = valid.replace("io.print(1)", "missing()");
    assert!(!tato::check_source(&invalid).1.is_empty());
}

#[test]
fn cli_hash_and_cache_reuse() {
    let dir = std::env::temp_dir().join(format!("tato-content-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("input.tato");
    let cache = dir.join("cache");
    let run = |cmd| std::process::Command::new(env!("CARGO_BIN_EXE_tato")).arg(cmd).arg(&source).env("TATO_CACHE_DIR", &cache).output().unwrap();
    let a = "fn f() -> Int { 1 } fn g() -> Int { f() } fn h() -> Int { 3 }";
    std::fs::write(&source, a).unwrap();
    let output = run("hash");
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap().lines().count(), 3);
    assert!(run("check").status.success());
    let path = cache.join(tato::content::VERSION);
    assert_eq!(std::fs::read_dir(&path).unwrap().count(), 3);
    let unchanged = path.join(&hash(a)[2]);
    let modified = std::fs::metadata(&unchanged).unwrap().modified().unwrap();
    std::fs::write(&source, a.replace("{ 1 }", "{ 2 }")).unwrap();
    assert!(run("check").status.success());
    assert_eq!(std::fs::read_dir(&path).unwrap().count(), 5);
    assert_eq!(std::fs::metadata(&unchanged).unwrap().modified().unwrap(), modified);
    std::fs::write(&unchanged, "broken").unwrap();
    assert!(run("check").status.success());
    assert!(serde_json::from_slice::<serde_json::Value>(&std::fs::read(unchanged).unwrap()).is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn locals_and_literals_do_not_reference_functions() {
    let a = "fn f() -> Int { 1 } fn g(f: Int) -> Int { f } fn h() -> Text { \"f\" }";
    let b = a.replace("{ 1 }", "{ 2 }");
    let a = hash(a);
    let b = hash(&b);
    assert_ne!(a[0], b[0]);
    assert_eq!(a[1..], b[1..]);
}
