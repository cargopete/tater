use std::process::Command;

#[test]
fn raft_schema_and_html() {
    let output = Command::new(env!("CARGO_BIN_EXE_tato")).args(["doc", "examples/raft/raft.tato", "--json"]).output().unwrap();
    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let schema = serde_json::from_str(include_str!("../docs/doc.schema.json")).unwrap();
    jsonschema::validator_for(&schema).unwrap().validate(&value).unwrap();
    let src = std::fs::read_to_string("examples/raft/raft.tato").unwrap();
    let items = tato::check_source(&src).0.unwrap();
    assert_eq!(value.as_array().unwrap().len(), items.iter().filter(|i| !matches!(i, tato::ast::Item::Test(_))).count());
    let output = Command::new(env!("CARGO_BIN_EXE_tato")).args(["doc", "examples/raft/raft.tato", "--html"]).output().unwrap();
    assert!(output.status.success());
    let html = String::from_utf8(output.stdout).unwrap();
    assert!(html.starts_with("<!doctype html>"));
    assert!(!html.contains("src="));
}

#[test]
fn examples_are_checked_and_executed() {
    for (code, passes) in [("assert(add(2) == 3)", true), ("assert(add(2) == 4)", false), ("missing()", false)] {
        let src = format!("/// <script>\n/// ```tato\n/// {code}\n/// ```\nfn add(n: Int) -> Int {{ n + 1 }}");
        let (items, diags) = tato::check_source(&src);
        assert!(diags.is_empty(), "{diags:?}");
        let items = items.unwrap();
        let results = tato::run_tests(&src, &items);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].result.is_ok(), passes);
        let entries = tato::doc::entries(&src, &items);
        assert!(tato::doc::html(&entries).contains("&lt;script&gt;"));
        assert_eq!(entries[0].examples.len(), 1);
    }
}

#[test]
fn failing_example_fails_cli() {
    let path = std::env::temp_dir().join(format!("tato-doc-{}.tato", std::process::id()));
    std::fs::write(&path, "/// ```tato\n/// assert(false)\n/// ```\nfn value() -> Int { 1 }\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tato")).arg("test").arg(&path).output().unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("doc value 1"));
}

#[test]
fn directory_docs_are_sorted_and_flags_are_exclusive() {
    let dir = std::env::temp_dir().join(format!("tato-doc-package-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("b.tato"), "fn second() -> Int { 2 }").unwrap();
    std::fs::write(dir.join("a.tato"), "fn first() -> Int { 1 }").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tato")).arg("doc").arg(&dir).arg("--json").output().unwrap();
    assert!(output.status.success());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value[0]["name"], "first");
    assert_eq!(value[1]["name"], "second");
    let output = Command::new(env!("CARGO_BIN_EXE_tato")).arg("doc").arg(&dir).args(["--json", "--html"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    std::fs::remove_dir_all(dir).unwrap();
}
