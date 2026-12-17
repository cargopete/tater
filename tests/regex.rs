use tato::{check_source, run_tests};

fn run(src: &str) {
    let (items, diagnostics) = check_source(src);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for result in run_tests(src, &items.unwrap()) {
        assert!(result.result.is_ok(), "{:?}", result.result);
    }
}

#[test]
fn operations() {
    run(r#"
test "regex" {
    let r = regex.compile("(a)(b)?")?;
    assert(regex.is_match(r, "a"));
    assert(regex.captures(r, "a") == Some([Some("a"), Some("a"), None]));
    assert(regex.captures(r, "x") == None);
    assert(regex.find(r, "x") == None);
    assert(list.len(regex.find_all(r, "a ab")) == 2);
    match regex.find(r, "éab") {
        Some(m) => { assert(m.text == "ab"); assert(m.start == 2); assert(m.end == 4) },
        None => { assert(false) }
    };
    assert(regex.split(r, "xaby") == ["x", "y"]);
    assert(regex.replace_all(r, "ab a", "$1!") == "a! a!");
    assert(is_err(regex.compile("[")));
    let empty = regex.compile("")?;
    assert(list.len(regex.find_all(empty, "é")) == 2)
}
"#);
}

#[test]
fn linear_time_pattern() {
    let input = format!("{}!", "a".repeat(10_000));
    let src = format!(r#"test "bounded" {{ let r = regex.compile("(a+)+$")?; assert(!regex.is_match(r, "{input}")) }}"#);
    let start = std::time::Instant::now();
    run(&src);
    assert!(start.elapsed() < std::time::Duration::from_secs(1));
}

#[test]
fn signatures_are_checked() {
    for src in [
        r#"fn f() -> Bool { regex.is_match("a", "a") }"#,
        r#"fn f() -> Regex { regex.compile("a") }"#,
        r#"fn f(r: Regex) -> Text { regex.replace_all(r, "a", 1) }"#,
    ] {
        assert!(!check_source(src).1.is_empty());
    }
}

#[test]
fn invalid_pattern_preserves_engine_message() {
    let src = r#"fn invalid() -> Result<Regex, Text> { regex.compile("[") }"#;
    let (items, diagnostics) = check_source(src);
    assert!(diagnostics.is_empty());
    let items = items.unwrap();
    let value = tato::interp::Interp::new(src, &items).call_named("invalid", vec![]).unwrap();
    assert_eq!(value, tato::interp::Value::Variant("Err".into(), vec![tato::interp::Value::Text(regex::Regex::new("[").unwrap_err().to_string())]));
}
