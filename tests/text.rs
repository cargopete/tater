use std::process::Command;

#[test]
fn text_programs() {
    let src = include_str!("text.tato");
    let (items, diagnostics) = tato::check_source(src);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let tests = tato::run_tests(src, &items.unwrap());
    assert!(!tests.is_empty());
    for test in tests {
        assert!(test.result.is_ok(), "{}: {:?}", test.name, test.result);
    }
}

#[test]
fn std_docs_include_text_signatures() {
    let output = Command::new(env!("CARGO_BIN_EXE_tato")).args(["doc", "--std"]).output().unwrap();
    assert!(output.status.success());
    let docs = String::from_utf8(output.stdout).unwrap();
    for signature in [
        "text.from_int(Int) -> Text",
        "text.len(Text) -> Int",
        "text.slice(Text, Int, Int) -> Text",
        "text.find(Text, Text) -> Option<Int>",
        "text.split(Text, Text) -> List<Text>",
        "text.to_int(Text) -> Option<Int>",
        "text.contains(Text, Text) -> Bool",
        "text.starts_with(Text, Text) -> Bool",
        "text.ends_with(Text, Text) -> Bool",
        "text.trim(Text) -> Text",
        "text.trim_start(Text) -> Text",
        "text.trim_end(Text) -> Text",
        "text.replace(Text, Text, Text) -> Text",
        "text.join(List<Text>, Text) -> Text",
        "text.upper(Text) -> Text",
        "text.lower(Text) -> Text",
        "text.repeat(Text, Int) -> Text",
        "text.pad_start(Text, Int, Text) -> Text",
        "text.pad_end(Text, Int, Text) -> Text",
        "text.chars(Text) -> List<Text>",
        "text.bytes(Text) -> List<Int>",
        "text.from_chars(List<Text>) -> Text",
    ] {
        assert!(docs.lines().any(|line| line == signature), "missing {signature}");
    }
}

#[test]
fn text_arguments_are_checked() {
    for call in [r#"text.slice("abc", "a", 3)"#, r#"text.join([1], ",")"#, r#"text.pad_end("a", 2)"#] {
        let src = format!("fn f() -> Text {{ {call} }}");
        assert!(!tato::check_source(&src).1.is_empty(), "{call}");
    }
}
