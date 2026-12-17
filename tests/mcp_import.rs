use std::process::Command;

fn fixture(output: &str) -> (std::path::PathBuf, String) {
    let path = std::env::temp_dir().join(format!("tato-import-{}-{}.tato", std::process::id(), output.len()));
    std::fs::write(&path, format!("type Answer = {{ value: Int }}\n/// Echo.\ntool echo(args: Int) -> Answer {{ Answer {{ value: args }} }}\n{output}"))
        .unwrap();
    let command = format!("'{}' mcp serve '{}'", env!("CARGO_BIN_EXE_tato"), path.display());
    (path, command)
}

#[test]
fn import_and_call_stdio_fixture() {
    let (path, command) = fixture("");
    let imported = Command::new(env!("CARGO_BIN_EXE_tato")).args(["mcp", "import", "fixture", &command]).output().unwrap();
    assert!(imported.status.success(), "{}", String::from_utf8_lossy(&imported.stderr));
    let source = String::from_utf8(imported.stdout).unwrap();
    assert!(source.contains("uses {mcp_fixture}"));
    let source =
        format!("{source}\nfn main() -> Result<Mcp66697874757265Tool6563686fOutput, Text> uses {{mcp_fixture}} {{ fixture_echo(Mcp66697874757265Tool6563686fInput {{ args: 42 }}) }}");
    let (items, diagnostics) = tato::check_source(&source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let items = items.unwrap();
    let mut interpreter = tato::interp::Interp::new(&source, &items);
    let value = interpreter.call_named("main", vec![]).unwrap();
    assert_eq!(tato::schema::encode(&value), serde_json::json!({"Ok":{"value":42}}));
    std::fs::remove_file(path).unwrap();
}

#[test]
fn decode_failure_is_typed_err() {
    let (path, command) = fixture(" ");
    let source = format!("type Input = {{ args: Int }}\ntype Wrong = {{ value: Bool }}\n/// Echo.\nextern tool echo(args: Input) -> Result<Wrong, Text> uses {{mcp_fixture}} = {} \"echo\"\nfn main() -> Result<Wrong, Text> uses {{mcp_fixture}} {{ echo(Input {{ args: 42 }}) }}", serde_json::json!(command));
    let (items, diagnostics) = tato::check_source(&source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let items = items.unwrap();
    let mut interpreter = tato::interp::Interp::new(&source, &items);
    let value = interpreter.call_named("main", vec![]).unwrap();
    assert!(tato::schema::encode(&value)["Err"].as_str().unwrap().contains("expected Bool"));
    std::fs::remove_file(path).unwrap();
}
