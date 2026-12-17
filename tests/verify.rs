//! `verify` blocks: generated inputs, counterexamples, the gate and the ranking.

use std::path::PathBuf;
use std::process::Command;
use tato::verify::{gate, prove, rank, run, Gate, Options, Status};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn outcomes(src: &str) -> Vec<tato::verify::Outcome> {
    let (items, diags) = tato::check_source(src);
    assert!(diags.is_empty(), "{:?}", diags);
    run(src, &items.unwrap(), &Options::default(), None)
}

#[test]
fn a_true_property_passes_on_every_input() {
    let o = outcomes("verify \"commutes\" (a: Int, b: Int) { a + b == b + a }");
    assert!(matches!(o[0].status, Status::Passed { cases: 100, .. }), "{:?}", o[0].status);
}

#[test]
fn a_false_property_gives_the_smallest_counterexample() {
    let o = outcomes("verify \"all small\" (x: Int) { x < 5 }");
    let Status::Failed { args, .. } = &o[0].status else { panic!("{:?}", o[0].status) };
    assert_eq!(args[0].1.debug(), "5");
    let d = o[0].diag().unwrap();
    assert_eq!(d.code, "E0409");
    assert!(d.message.contains("counterexample: x = 5"), "{}", d.message);
}

#[test]
fn lists_text_and_records_shrink_too() {
    let o = outcomes("type P = { n: Int, tags: List<Int> }\nverify \"p\" (p: P) { p.n < 3 }");
    let Status::Failed { args, .. } = &o[0].status else { panic!("{:?}", o[0].status) };
    assert_eq!(args[0].1.debug(), "P { n: 3, tags: [] }");
}

#[test]
fn inputs_come_from_the_types_including_sums_and_options() {
    let src = "type Shape = Dot | Box(Int, Int) | Pair(Shape, Shape)\n\
               fn is_dot(s: Shape) -> Bool { match s { Dot => true, _ => false } }\n\
               verify \"never a box\" (s: Shape) { s != Box(0, 0) && !is_dot(s) || is_dot(s) || true }\n\
               verify \"some ints are None\" (o: Option<Int>) { is_ok(Ok(o)) }\n\
               verify \"dots only\" (s: Shape) { is_dot(s) }";
    let o = outcomes(src);
    assert!(o[0].passed() && o[1].passed());
    let Status::Failed { args, .. } = &o[2].status else { panic!("{:?}", o[2].status) };
    // The simplest shape that is not a dot has no children to shrink.
    assert!(args[0].1.debug().starts_with("Box(") || args[0].1.debug().starts_with("Pair("), "{}", args[0].1.debug());
}

#[test]
fn requires_filters_inputs_and_too_strict_a_filter_gives_up() {
    let o = outcomes("verify \"p\" (x: Int) requires x > 0 { x > 0 }\nverify \"q\" (x: Int) requires x > 100000 { true }");
    assert!(matches!(o[0].status, Status::Passed { discarded, .. } if discarded > 0));
    assert!(matches!(o[1].status, Status::GaveUp { passed: 0, .. }));
    assert_eq!(o[1].diag().unwrap().code, "E0410");
}

#[test]
fn a_failing_contract_inside_the_property_is_a_counterexample() {
    let src = "fn half(x: Int) -> Int requires x > 0 { x / 2 }\nverify \"half\" (x: Int) { half(x) >= 0 }";
    let o = outcomes(src);
    let Status::Failed { args, cause, .. } = &o[0].status else { panic!("{:?}", o[0].status) };
    assert_eq!(args[0].1.debug(), "0");
    assert_eq!(cause.as_ref().unwrap().code, "E0403");
}

#[test]
fn runs_are_repeatable_and_the_seed_changes_them() {
    let src = "verify \"p\" (x: Int, y: Int) { x + y < 30 }";
    let first = |seed: u64| {
        let (items, _) = tato::check_source(src);
        let o = run(src, &items.unwrap(), &Options { seed, ..Options::default() }, None);
        let Status::Failed { passed, .. } = o[0].status else { panic!() };
        passed
    };
    assert_eq!(first(1), first(1));
    assert!((2..40).any(|s| first(s) != first(1)));
}

#[test]
fn the_checker_wants_a_bool_and_known_types() {
    let code = |s: &str| tato::check_source(s).1.iter().map(|d| d.code).collect::<Vec<_>>();
    assert_eq!(code("verify \"p\" (x: Int) { x }"), ["E0408"]);
    assert_eq!(code("verify \"p\" (x: Int) requires x { true }"), ["E0408"]);
    assert_eq!(code("verify \"p\" (x: Nope) { true }"), ["E0203"]);
    assert_eq!(code("verify \"p\" (x: Int) { y == 1 }"), ["E0202"]);
    assert_eq!(code("verify \"p\" (x: Int) { true }\nverify \"p\" (x: Int) { true }"), ["E0207"]);
    assert_eq!(code("verify \"p\" (x: Int, x: Int) { true }"), ["E0207"]);
}

#[test]
fn the_gate_feeds_the_counterexample_back_and_stops_at_the_bound() {
    let attempts = [
        "fn clamp(x: Int, hi: Int) -> Int { x }\nverify \"bounded\" (x: Int, hi: Int) { clamp(x, hi) <= hi }",
        "fn clamp(x: Int, hi: Int) -> Int { if x > hi { hi + 1 } else { x } }\nverify \"bounded\" (x: Int, hi: Int) { clamp(x, hi) <= hi }",
        "fn clamp(x: Int, hi: Int) -> Int { if x > hi { hi } else { x } }\nverify \"bounded\" (x: Int, hi: Int) { clamp(x, hi) <= hi }",
    ];
    let mut seen: Vec<Vec<String>> = vec![];
    let g = gate(
        5,
        |n, feedback| {
            seen.push(feedback.iter().map(|d| format!("{} {}", d.code, d.message)).collect());
            attempts[n - 1].to_string()
        },
        |src| prove(src, &Options::default()).diags,
    );
    let Gate::Accepted { attempts: n, .. } = g else { panic!("not accepted") };
    assert_eq!(n, 3);
    assert!(seen[0].is_empty());
    assert!(seen[1][0].starts_with("E0409") && seen[1][0].contains("counterexample: x = 0, hi = -1"), "{:?}", seen[1]);
    assert!(seen[2][0].contains("counterexample: x = 0, hi = -1"), "{:?}", seen[2]);

    let g = gate(2, |_, _| attempts[0].to_string(), |src| prove(src, &Options::default()).diags);
    let Gate::Rejected { attempts: n, feedback, .. } = g else { panic!("accepted") };
    assert_eq!((n, feedback[0].code), (2, "E0409"));
}

#[test]
fn the_gate_also_holds_back_programs_that_do_not_check_or_fail_a_test() {
    let p = prove("fn f() -> Int { \"a\" }", &Options::default());
    assert_eq!(p.diags[0].code, "E0201");
    let p = prove("test \"t\" { assert(1 == 2) }", &Options::default());
    assert_eq!((p.diags[0].code, p.tests), ("E0405", 1));
    let p = prove("verify \"p\" (x: Int) { x == x }", &Options::default());
    assert!(p.ok() && p.verified == 1);
}

#[test]
fn rank_puts_proven_programs_first() {
    let good = "fn f(x: Int) -> Int { x }\nverify \"id\" (x: Int) { f(x) == x }";
    let bad = "fn f(x: Int) -> Int { x + 1 }\nverify \"id\" (x: Int) { f(x) == x }";
    let broken = "fn f(x: Int) -> Int { x ";
    let r = rank(&[broken.into(), bad.into(), good.into()], &Options::default());
    assert_eq!(r.iter().map(|r| r.index).collect::<Vec<_>>(), [2, 1, 0]);
    assert_eq!((r[0].failed, r[0].verified), (0, 1));
    assert_eq!((r[1].failed, r[1].verified), (1, 0));
    assert!(r[2].errors > 0);
}

#[test]
fn the_example_verifies_and_the_broken_one_does_not() {
    let (c, out, _) = tato(&["verify", "examples/verify/clamp.tato"]);
    assert_eq!(c, 0, "{}", out);
    assert!(out.contains("verify result: ok. 4 passed; 0 failed"), "{}", out);
    let (c, out, _) = tato(&["verify", "tests/verify/broken_clamp.tato"]);
    assert_eq!(c, 1);
    assert!(out.contains("counterexample: x = 1, lo = 0, hi = 0"), "{}", out);
    assert!(out.contains("E0410"), "{}", out);
}

#[test]
fn json_output_carries_the_counterexample_and_flags_are_checked() {
    let (c, out, _) = tato(&["verify", "tests/verify/broken_clamp.tato", "--json", "--cases=50"]);
    assert_eq!(c, 1);
    let lines: Vec<serde_json::Value> = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines[0]["status"], "fail");
    assert_eq!(lines[0]["counterexample"], serde_json::json!({"x": 1, "lo": 0, "hi": 0}));
    assert_eq!(lines[0]["diagnostic"]["code"], "E0409");
    assert_eq!(lines[1]["status"], "gave_up");
    assert_eq!(lines[2]["summary"]["failed"], 2);
    assert_eq!(tato(&["verify", "examples/verify/clamp.tato", "--cases=0"]).0, 2);
}
