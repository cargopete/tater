use std::path::Path;

fn without_spans(items: &[tato::ast::Item]) -> String {
    let debug = format!("{items:?}");
    let mut out = String::new();
    let mut rest = debug.as_str();
    while let Some(at) = rest.find("Span {") {
        out.push_str(&rest[..at]);
        let end = rest[at..].find('}').unwrap() + at + 1;
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn corpus(dir: &Path, count: &mut usize) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            corpus(&path, count);
        } else if path.extension().is_some_and(|e| e == "tato") {
            let src = std::fs::read_to_string(&path).unwrap();
            let Ok(before) = tato::parser::parse(&src) else { continue };
            let formatted = tato::format::format(&src).unwrap();
            let after = tato::parser::parse(&formatted).unwrap_or_else(|e| panic!("{}: {e:?}\n{formatted}", path.display()));
            assert_eq!(without_spans(&before), without_spans(&after), "{}", path.display());
            assert_eq!(formatted, tato::format::format(&formatted).unwrap(), "{}", path.display());
            *count += 1;
        }
    }
}

#[test]
fn every_parseable_example_and_golden_preserves_ast_and_is_idempotent() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut count = 0;
    corpus(&root.join("examples"), &mut count);
    corpus(&root.join("tests/golden"), &mut count);
    assert!(count >= 25, "only tested {count} files");
}
