use tato::check::CheckCache;

#[test]
fn body_edits_reuse_checks_and_signature_edits_invalidate() {
    let mut cache = CheckCache::default();
    let src = "fn value() -> Int { 1 }\nfn main() -> Int { value() }";
    assert!(cache.check(src).1.is_empty());
    assert_eq!(cache.checked_bodies, 2);
    assert!(cache.check(&src.replace("{ 1 }", "{ 2 }")).1.is_empty());
    assert_eq!(cache.checked_bodies, 1);
    let broken = src.replace("value() -> Int { 1 }", "value() -> Bool { true }");
    let cached = cache.check(&broken).1;
    let fresh = tato::check_source(&broken).1;
    assert!(!cached.is_empty());
    assert_eq!(tato::diag::render_json(&cached, "test", &broken), tato::diag::render_json(&fresh, "test", &broken));
    assert_eq!(cache.checked_bodies, 2);
}

#[test]
fn errors_and_shifted_spans_match_uncached_diagnostics() {
    let mut cache = CheckCache::default();
    for src in [
        "fn main() -> Int { 1 }",
        "fn main() -> Int { true }",
        "fn main() -> Int { true }",
        "\nfn main() -> Int { true }",
        "fn main() -> Int {",
        "fn main() -> Int { 2 }",
    ] {
        let cached = cache.check(src).1;
        let fresh = tato::check_source(src).1;
        assert_eq!(tato::diag::render_json(&cached, "test", src), tato::diag::render_json(&fresh, "test", src));
    }
}

#[test]
fn contracts_duplicates_and_transitive_effects_match_fresh_checks() {
    let mut cache = CheckCache::default();
    for src in [
        "fn value() -> Int { 1 } fn main() -> Int { value() }",
        "fn value() -> Int requires true { 1 } fn main() -> Int { value() }",
        "fn value() -> Int requires 1 { 1 } fn main() -> Int { value() }",
        "fn value() -> Int { 1 } fn value() -> Int { 2 } fn main() -> Int { value() }",
        "fn value() -> Unit { } fn main() -> Unit { value() }",
        "fn value() -> Unit { io.print(\"hello\") } fn main() -> Unit { value() }",
    ] {
        let cached = cache.check(src).1;
        let fresh = tato::check_source(src).1;
        assert_eq!(tato::diag::render_json(&cached, "test", src), tato::diag::render_json(&fresh, "test", src));
    }
}
