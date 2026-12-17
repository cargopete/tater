//! `%` and the `math` namespace, run through the interpreter.

use tato::check_source;
use tato::interp::Interp;

/// Runs `fn main() -> T { <body> }` and gives the printed value, or the error code and message.
fn run(ret: &str, body: &str) -> Result<String, (String, String)> {
    let src = format!("fn main() -> {} {{ {} }}", ret, body);
    let (items, diags) = check_source(&src);
    assert!(diags.is_empty(), "{}: {:?}", src, diags);
    let items = items.unwrap();
    let mut i = Interp::new(&src, &items);
    i.run_main().map(|v| v.to_string()).map_err(|d| (d.code.to_string(), d.message.clone()))
}

fn int(body: &str) -> String {
    run("Int", body).unwrap_or_else(|e| panic!("{}: {:?}", body, e))
}

fn fails(body: &str, msg: &str) {
    let (code, m) = run("Int", body).unwrap_err();
    assert_eq!((code.as_str(), m.as_str()), ("E0406", msg), "{}", body);
}

fn res(body: &str) -> String {
    let wrapped = format!("match {} {{ Ok(n) => \"Ok(\" + text.from_int(n) + \")\", Err(e) => \"Err(\" + e + \")\" }}", body);
    run("Text", &wrapped).unwrap_or_else(|e| panic!("{}: {:?}", body, e))
}

const MIN: &str = "(-9223372036854775807 - 1)";
const MAX: &str = "9223372036854775807";

#[test]
fn remainder_takes_the_sign_of_the_dividend() {
    assert_eq!(int("7 % 3"), "1");
    assert_eq!(int("-7 % 3"), "-1");
    assert_eq!(int("7 % -3"), "1");
    assert_eq!(int("-7 % -3"), "-1");
    assert_eq!(int("6 % 3"), "0");
    // Same precedence as `*` and `/`, left to right.
    assert_eq!(int("2 + 7 % 4 * 2"), "8");
    assert_eq!(int("17 / 5 % 2"), "1");
}

#[test]
fn remainder_failures_are_e0406() {
    fails("1 % 0", "division by zero");
    fails(&format!("{} % -1", MIN), "integer overflow");
}

#[test]
fn abs_min_max_clamp() {
    assert_eq!(int("math.abs(-5)"), "5");
    assert_eq!(int("math.abs(5)"), "5");
    fails(&format!("math.abs({})", MIN), "integer overflow");
    assert_eq!(int("math.min(3, -4)"), "-4");
    assert_eq!(int("math.max(3, -4)"), "3");
    assert_eq!(int("math.clamp(15, 0, 10)"), "10");
    assert_eq!(int("math.clamp(-5, 0, 10)"), "0");
    assert_eq!(int("math.clamp(5, 0, 10)"), "5");
    assert_eq!(int("math.clamp(5, 5, 5)"), "5");
    fails("math.clamp(5, 10, 0)", "math.clamp: lower bound is above upper bound");
}

#[test]
fn pow_gcd_lcm() {
    assert_eq!(int("math.pow(2, 10)"), "1024");
    assert_eq!(int("math.pow(-2, 3)"), "-8");
    assert_eq!(int("math.pow(7, 0)"), "1");
    assert_eq!(int("math.pow(0, 0)"), "1");
    assert_eq!(int("math.pow(2, 62)"), "4611686018427387904");
    fails("math.pow(2, 63)", "integer overflow");
    fails("math.pow(2, -1)", "negative exponent");
    assert_eq!(int("math.gcd(12, 18)"), "6");
    assert_eq!(int("math.gcd(-12, 18)"), "6");
    assert_eq!(int("math.gcd(0, 5)"), "5");
    assert_eq!(int("math.gcd(0, 0)"), "0");
    fails(&format!("math.gcd({}, 0)", MIN), "integer overflow");
    assert_eq!(int("math.lcm(4, 6)"), "12");
    assert_eq!(int("math.lcm(-4, 6)"), "12");
    assert_eq!(int("math.lcm(0, 6)"), "0");
    fails(&format!("math.lcm({}, 2)", MAX), "integer overflow");
}

#[test]
fn checked_variants_return_results() {
    assert_eq!(res("math.checked_add(1, 2)"), "Ok(3)");
    assert_eq!(res(&format!("math.checked_add({}, 1)", MAX)), "Err(integer overflow)");
    assert_eq!(res("math.checked_sub(1, 2)"), "Ok(-1)");
    assert_eq!(res(&format!("math.checked_sub({}, 1)", MIN)), "Err(integer overflow)");
    assert_eq!(res("math.checked_mul(6, 7)"), "Ok(42)");
    assert_eq!(res(&format!("math.checked_mul({}, 2)", MAX)), "Err(integer overflow)");
    assert_eq!(res("math.checked_div(7, 2)"), "Ok(3)");
    assert_eq!(res("math.checked_div(7, 0)"), "Err(division by zero)");
    assert_eq!(res(&format!("math.checked_div({}, -1)", MIN)), "Err(integer overflow)");
    assert_eq!(res("math.checked_rem(7, 4)"), "Ok(3)");
    assert_eq!(res("math.checked_rem(7, 0)"), "Err(division by zero)");
    assert_eq!(res(&format!("math.checked_rem({}, -1)", MIN)), "Err(integer overflow)");
    assert_eq!(res("math.checked_pow(3, 4)"), "Ok(81)");
    assert_eq!(res("math.checked_pow(10, 19)"), "Err(integer overflow)");
    assert_eq!(res("math.checked_pow(2, -1)"), "Err(negative exponent)");
    assert_eq!(res("math.checked_abs(-3)"), "Ok(3)");
    assert_eq!(res(&format!("math.checked_abs({})", MIN)), "Err(integer overflow)");
    assert_eq!(res("math.checked_lcm(4, 6)"), "Ok(12)");
    assert_eq!(res(&format!("math.checked_lcm({}, 2)", MAX)), "Err(integer overflow)");
}

#[test]
fn checked_results_can_be_matched() {
    let body = "match math.checked_div(1, 0) { Ok(n) => n, Err(_) => -1 }";
    assert_eq!(int(body), "-1");
}

#[test]
fn math_is_type_checked() {
    let codes = |s: &str| check_source(s).1.iter().map(|d| d.code).collect::<Vec<_>>();
    assert_eq!(codes("fn f() -> Int { math.abs(\"x\") }"), vec!["E0201"]);
    assert_eq!(codes("fn f() -> Int { math.checked_add(1, 2) }"), vec!["E0201"]);
    assert_eq!(codes("fn f() -> Int { math.sqrt(4) }"), vec!["E0202"]);
    assert_eq!(codes("fn f() -> Int { 4 % true }"), vec!["E0201"]);
    assert!(!codes("fn f() -> Int { math.max(1) }").is_empty(), "wrong arity");
}

#[test]
fn mod_spelled_as_a_word_is_fixed_to_percent() {
    let (fixed, _) = tato::fix::fix("fn f(n: Int) -> Int { n mod 3 }", Applicability::Suggested);
    assert_eq!(fixed, "fn f(n: Int) -> Int { n % 3 }");
}
use tato::diag::Applicability;
