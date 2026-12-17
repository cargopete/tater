#[test]
fn extern_declarations_require_a_typed_boundary() {
    for declaration in [
        "extern tool bad(x: Int) -> Result<Int, Text> uses {mcp_test} = \"server\" \"bad\"",
        "extern tool bad(x: Input) -> Int uses {mcp_test} = \"server\" \"bad\"",
        "extern tool bad(x: Input) -> Result<Int, Text> uses {io} = \"server\" \"bad\"",
        "extern tool bad(x: Input) -> Result<Int, Text> uses {mcp_test} requires true = \"server\" \"bad\"",
    ] {
        let source = format!("type Input = {{ value: Int }}\n/// Remote tool.\n{declaration}");
        let (_, diagnostics) = tato::check_source(&source);
        assert!(diagnostics.iter().any(|d| d.code == "E0702"), "accepted invalid extern: {declaration}");
    }
}

#[test]
fn imported_effect_must_be_declared_by_callers() {
    let source = "type Input = { value: Int }\n/// Remote tool.\nextern tool remote(x: Input) -> Result<Int, Text> uses {mcp_test} = \"server\" \"remote\"\nfn main() -> Result<Int, Text> { remote(Input { value: 1 }) }";
    let (_, diagnostics) = tato::check_source(source);
    assert!(diagnostics.iter().any(|d| d.code == "E0301"), "lost the imported effect");
}
