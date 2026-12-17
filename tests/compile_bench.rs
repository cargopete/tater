#[path = "../benches/compile_support/mod.rs"]
mod support;

#[test]
fn corpus_is_deterministic_and_checks() {
    let source = support::corpus();
    assert_eq!(source, support::corpus());
    assert_eq!(source.lines().count(), 100_000);
    let (items, diagnostics) = tato::check_source(&source);
    assert!(items.is_some());
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn throughput_threshold() {
    assert!(!support::regression(90.0, 100.0));
    assert!(support::regression(89.99, 100.0));
    assert!(!support::regression(110.0, 100.0));
    for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(support::regression(invalid, 100.0));
        assert!(support::regression(100.0, invalid));
    }
}
