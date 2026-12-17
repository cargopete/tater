use tato::{check_source, interp::Interp};

fn run(src: &str) {
    let (items, diagnostics) = check_source(src);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for result in tato::run_tests(src, &items.unwrap()) {
        assert!(result.result.is_ok(), "{:?}", result.result.err());
    }
}

#[test]
fn timestamps_and_arithmetic() {
    for s in ["2026-12-17T12:34:56Z", "2024-02-29T23:59:59.123456789+05:30", "1969-12-31T23:00:00-01:00"] {
        run(&format!(
            r#"
test "roundtrip" {{
    let a = time.parse_rfc3339("{s}")?;
    assert(time.parse_rfc3339(time.format_rfc3339(a)) == Ok(a));
    let b = time.add(a, time.duration(86400))?;
    assert(time.seconds(time.diff(b, a)) == 86400);
    assert(time.add(b, time.diff(a, b)) == Ok(a))
}}
"#
        ));
    }
    run(r#"
test "dates" {
    assert(is_err(time.parse_date("2026-02-30")));
    assert(is_err(time.parse_date("2025-02-29")));
    assert(is_err(time.parse_rfc3339("nonsense")));
    let d = time.parse_date("2024-02-29")?;
    assert(time.weekday(d) == 4);
    assert(time.format_rfc3339(time.add(d, time.duration(86400))?) == "2024-03-01T00:00:00Z");
    assert(time.format_rfc3339(time.parse_rfc3339("1970-01-01T01:00:00+01:00")?) == "1970-01-01T00:00:00Z");
    assert(is_err(time.from_unix(9223372036854775807)))
}
"#);
}

#[test]
fn fixed_clock_is_local_and_repeatable() {
    let src = "fn main() -> Int uses {time} { time.now() }";
    let (items, diagnostics) = check_source(src);
    assert!(diagnostics.is_empty());
    let items = items.unwrap();
    let mut interpreter = Interp::new(src, &items);
    interpreter.fixed_time = Some(42);
    for _ in 0..3 {
        assert_eq!(interpreter.run_main().unwrap(), tato::interp::Value::Int(42));
    }
    assert_eq!(Interp::new(src, &items).fixed_time, None);
}

#[test]
fn clock_remains_an_effect() {
    assert!(!check_source("fn main() -> Int { time.now() }").1.is_empty());
    assert!(!check_source("fn main() -> Text { time.format_rfc3339(1) }").1.is_empty());
}
