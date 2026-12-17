use tato::{check_source, run_tests};

#[test]
fn fold_values_scopes_and_remainders() {
    let src = r#"
fn sum(xs: List<Int>) -> Int { fold x in xs from total = 0 { total + x } }
test "fold" {
    assert(sum([]) == 0);
    assert(sum([1, 2, 3]) == 6);
    let x = 7;
    assert((fold x in [1, 2] from a = 0 { a + x }) == 3);
    assert(x == 7);
    assert((fold x in [1, 2] from a = 0 { a + (fold y in [3, 4] from b = 0 { b + x * y }) }) == 21);
    assert(7 % 3 == 1);
    assert(-7 % 3 == -1);
    assert(2 + 7 % 3 * 4 == 6);
    ()
}
"#;
    let (items, diagnostics) = check_source(src);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for result in run_tests(src, &items.unwrap()) {
        assert!(result.result.is_ok(), "{:?}", result.result);
    }
}

#[test]
fn fold_rejects_wrong_types_and_duplicate_bindings() {
    for expression in ["fold x in 3 from a = 0 { a }", "fold x in [1] from a = 0 { true }", "fold x in [1] from x = 0 { x }"] {
        let source = format!("fn main() -> Int {{ {expression} }}");
        assert!(!check_source(&source).1.is_empty(), "{source}");
    }
}

#[test]
fn remainder_errors_do_not_panic() {
    for expression in ["1 % 0", "(-9223372036854775807 - 1) % -1"] {
        let source = format!("test \"bad\" {{ {expression}; () }}");
        let (items, diagnostics) = check_source(&source);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert!(run_tests(&source, &items.unwrap())[0].result.is_err());
    }
}

#[test]
fn fold_propagates_errors_and_tracks_effects() {
    let source = r#"
fn positive(xs: List<Int>) -> Result<Int, Text> {
    Ok(fold x in xs from total = 0 {
        let n = if x < 0 { Err("negative") } else { Ok(x) };
        total + n?
    })
}
test "propagation" {
    assert(positive([1, 2]) == Ok(3));
    assert(positive([1, -2, 3]) == Err("negative"));
    ()
}
"#;
    let (items, diagnostics) = check_source(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    for result in run_tests(source, &items.unwrap()) {
        assert!(result.result.is_ok(), "{:?}", result.result);
    }
    let source = "fn f() -> Unit uses {} { fold x in [1] from acc = () { io.print(text.from_int(x)) } }";
    assert!(check_source(source).1.iter().any(|d| d.code.starts_with("E03")));
    assert!(!check_source("fn f() -> Int { fold x in [1] from acc = 0 { x }; acc }").1.is_empty());
}

#[test]
fn from_remains_a_valid_identifier() {
    let source = "type Pair = { from: Int } fn value(from: Pair) -> Int { fold x in [from.from] from total = 0 { total + x } }";
    assert!(check_source(source).1.is_empty());
}
