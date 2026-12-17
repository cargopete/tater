//! Language-level tests: valid programs, each check family, runtime contracts,
//! golden JSON snapshots, fix round-trip and explain coverage.

use std::fs;
use std::path::PathBuf;
use tato::diag::Applicability;
use tato::fix::apply;
use tato::interp::Interp;
use tato::{check_json, check_source, fix_source, run_tests};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn files(dir: &str, ext: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(root().join(dir)).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == ext)).collect();
    v.sort();
    v
}

fn codes(src: &str) -> Vec<&'static str> {
    check_source(src).1.iter().map(|d| d.code).collect()
}

fn golden(name: &str) -> String {
    fs::read_to_string(root().join("tests/golden").join(name)).unwrap()
}

#[test]
fn examples_check_clean_and_tests_pass() {
    let ex = files("examples", "tato");
    assert!(ex.len() >= 2);
    for p in ex {
        let src = fs::read_to_string(&p).unwrap();
        let (items, diags) = check_source(&src);
        assert!(diags.is_empty(), "{}: {:?}", p.display(), diags);
        let results = run_tests(&src, &items.unwrap());
        assert!(!results.is_empty());
        for r in results {
            assert!(r.result.is_ok(), "{}: test {} failed: {:?}", p.display(), r.name, r.result);
        }
    }
}

#[test]
fn examples_run_main() {
    for p in files("examples", "tato") {
        let src = fs::read_to_string(&p).unwrap();
        let items = check_source(&src).0.unwrap();
        let mut i = tato::interp::Interp::new(&src, &items);
        let v = i.run_main().unwrap_or_else(|d| panic!("{}: {:?}", p.display(), d));
        assert_eq!(v.to_string(), "Ok(())");
        assert!(!i.output.is_empty());
    }
}

#[test]
fn shop_run_uses_net_stub() {
    let src = fs::read_to_string(root().join("examples/shop.tato")).unwrap();
    let items = check_source(&src).0.unwrap();
    let mut i = tato::interp::Interp::new(&src, &items);
    i.run_main().unwrap();
    assert_eq!(i.output[0], "[net.post stub] would POST 500 to https://pay.example/charge");
    assert_eq!(i.output.last().unwrap(), "Paid");
}

#[test]
fn type_mismatch() {
    assert_eq!(codes(&golden("type_mismatch.tato")), vec!["E0201"]);
    assert_eq!(codes("fn f(x: Int) -> Bool { x + true }"), vec!["E0201", "E0201"]);
    assert_eq!(codes("fn f() -> Int { if true { 1 } else { \"a\" } }"), vec!["E0201"]);
    assert!(codes("fn f() -> Option<Int> { None }").is_empty());
    assert_eq!(codes("fn f() -> Option<Int> { Some(\"x\") }"), vec!["E0201"]);
    assert_eq!(codes("fn f() -> List<Int> { [1, \"a\"] }"), vec!["E0201"]);
}

#[test]
fn no_null_no_any() {
    assert_eq!(codes("fn f(x: Any) -> Unit { () }"), vec!["E0203"]);
    assert_eq!(codes("fn f() -> Unit { null }"), vec!["E0202"]);
}

#[test]
fn non_exhaustive_match_has_suggested_fix() {
    let src = golden("non_exhaustive.tato");
    let (_, d) = check_source(&src);
    assert_eq!(d.len(), 2);
    assert!(d.iter().all(|d| d.code == "E0204"));
    assert!(d[0].message.contains("`Square`, `Dot`"));
    for x in &d {
        assert_eq!(x.fixes.len(), 1);
        assert_eq!(x.fixes[0].applicability, Applicability::Suggested);
    }
    // Suggested fixes are not applied by `tato fix`...
    assert_eq!(fix_source(&src).1, 0);
    // ...but applying them by hand makes the match exhaustive.
    let mut edits: Vec<_> = d.iter().flat_map(|d| d.fixes[0].edits.clone()).collect();
    edits.sort_by_key(|e| std::cmp::Reverse(e.span.start));
    let mut fixed = src.clone();
    for e in edits {
        fixed.replace_range(e.span.start..e.span.end, &e.insert);
    }
    assert!(codes(&fixed).is_empty(), "{}", fixed);
    assert!(fixed.contains("Square(_) => todo()"));
    // A wildcard arm is exhaustive; Int matches need one.
    assert!(codes("type L = A | B\nfn f(l: L) -> Int { match l { A => 1, _ => 2 } }").is_empty());
    assert_eq!(codes("fn f(x: Int) -> Int { match x { Foo => 1 } }"), vec!["E0204", "E0209"]);
}

#[test]
fn undeclared_effect() {
    let d = check_source(&golden("host_effects.tato")).1;
    assert_eq!(d.iter().map(|d| d.code).collect::<Vec<_>>(), vec!["E0301", "E0301"]);
    assert!(d[0].message.contains("`time.now`"));
    assert_eq!(d[0].fixes[0].edits[0].insert, ", time");
    assert_eq!(d[1].fixes[0].edits[0].insert, " uses {io}");
    assert_eq!(d[1].fixes[0].applicability, Applicability::Safe);
    assert_eq!(codes("fn f() -> Unit uses {} { io.print(1) }"), vec!["E0301"]);
    assert_eq!(codes("fn f() -> Unit uses {disk} { () }"), vec!["E0302"]);
}

#[test]
fn effects_are_checked_transitively_through_signatures() {
    let src = golden("effect_chain.tato");
    assert_eq!(codes(&src), vec!["E0301"]);
    let (fixed, n) = fix_source(&src);
    assert_eq!(n, 2, "fix walks the chain: relay first, then top");
    assert!(fixed.contains("fn top(n: Int) -> Result<Unit, Text> uses {net}"));
    assert!(codes(&fixed).is_empty());
}

#[test]
fn forbidden_effect_rule_is_transitive() {
    let d = check_source(&golden("forbidden_rule.tato")).1;
    assert_eq!(d.iter().map(|d| d.code).collect::<Vec<_>>(), vec!["E0601", "E0601"]);
    assert!(d[0].message.contains("transitively, via `lookup` -> `fetch_rate` -> `net.post`"), "{}", d[0].message);
    assert!(d[1].message.contains("`tax_a`"));
    // `tax_?` does not match `tax_ab`.
    assert!(!d.iter().any(|d| d.message.contains("tax_ab")));
    // The spec example: a pure-looking price fn that calls `charge` breaks the rule.
    let shop = fs::read_to_string(root().join("examples/shop.tato")).unwrap();
    let bad = shop.replace("{ Money { cents: unit.cents * qty } }", "{ charge(unit)?; Money { cents: unit.cents * qty } }");
    let c = codes(&bad);
    assert!(c.contains(&"E0601"), "{:?}", c);
}

#[test]
fn machine_never_violated() {
    let d = check_source(&golden("never_violated.tato")).1;
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].code, "E0505");
    assert!(d[0].message.contains("Cancelled --reopen--> Draft --pay--> Paid --ship--> Shipped"));
}

#[test]
fn machine_unreachable_and_stuck_states() {
    let d = check_source(&golden("unreachable_state.tato")).1;
    assert_eq!(d.iter().map(|d| d.code).collect::<Vec<_>>(), vec!["E0501", "E0501"]);
    assert_eq!(codes("machine M {\n states A, B, C\n initial A\n final C\n on go: A -> B\n on end: A -> C\n}"), vec!["E0502"]);
}

#[test]
fn machine_final_duplicate_and_unknown() {
    assert_eq!(codes(&golden("machine_misc.tato")), vec!["E0504", "E0503", "E0506"]);
}

#[test]
fn machine_events_typecheck() {
    let m = "machine M { states A, B initial A final B on go: A -> B }\n";
    assert!(codes(&format!("{}fn f() -> Result<M, Text> {{ M.go(M.A) }}", m)).is_empty());
    assert_eq!(codes(&format!("{}fn f() -> Result<M, Text> {{ M.stop(M.A) }}", m)), vec!["E0202"]);
    assert_eq!(codes(&format!("{}fn f() -> Result<M, Text> {{ M.go(1) }}", m)), vec!["E0201"]);
}

#[test]
fn contracts_static() {
    assert_eq!(codes(&golden("contracts.tato")), vec!["E0401", "E0402"]);
}

#[test]
fn contract_failure_at_runtime() {
    let src = fs::read_to_string(root().join("tests/runtime/contract_fail.tato")).unwrap();
    let (items, d) = check_source(&src);
    assert!(d.is_empty(), "{:?}", d);
    let items = items.unwrap();
    let r = run_tests(&src, &items);
    let got: Vec<Option<&str>> = r.iter().map(|r| r.result.as_ref().err().map(|d| d.code)).collect();
    assert_eq!(got, vec![Some("E0403"), Some("E0404"), Some("E0405"), None]);
    let e = r[0].result.as_ref().unwrap_err();
    assert!(e.notes[0].0.contains("qty = 0"));
    let mut i = tato::interp::Interp::new(&src, &items);
    assert_eq!(i.run_main().unwrap_err().code, "E0403");
}

#[test]
fn runtime_errors_are_diagnostics() {
    let run = |s: &str| {
        let items = check_source(s).0.unwrap();
        let mut i = tato::interp::Interp::new(s, &items);
        i.run_main().map_err(|d| d.code)
    };
    assert_eq!(run("fn main() -> Int { 1 / 0 }"), Err("E0406"));
    assert_eq!(run("fn main() -> Int { 9223372036854775807 + 1 }"), Err("E0406"));
    assert_eq!(run("fn main() -> Result<Int, Text> { Err(\"boom\") }"), Err("E0406"));
    assert_eq!(run("fn f() -> Int { 1 }"), Err("E0210"));
    assert_eq!(run("fn main() -> Int { loop(0) }\nfn loop(n: Int) -> Int { loop(n + 1) }"), Err("E0406"));
    let t = "test \"t\" { let x: Result<Int, Text> = Err(\"no\"); x?; () }";
    let items = check_source(t).0.unwrap();
    assert_eq!(run_tests(t, &items)[0].result.as_ref().unwrap_err().code, "E0407");
}

#[test]
fn syntax_errors() {
    assert_eq!(codes(&golden("syntax_error.tato")), vec!["E0101"]);
    assert_eq!(codes(&golden("line_comment.tato")), vec!["E0104"]);
    assert_eq!(codes("fn f() -> Text { \"abc }"), vec!["E0102"]);
    assert_eq!(codes("fn f() -> Int { 1 @ 2 }"), vec!["E0103"]);
    assert_eq!(codes("fn f() -> Int { 99999999999999999999 }"), vec!["E0105"]);
    assert_eq!(codes("fn badName() -> Int { 1 }"), vec!["E0106"]);
    assert_eq!(codes("fn f() -> Int { 1 }\n/// dangling"), vec!["E0107"]);
    assert_eq!(codes("fn f() -> Int { 1; }"), vec!["E0108"]);
}

#[test]
fn a_hole_can_stand_for_anything() {
    assert!(codes("fn f() -> Int { match todo() { Some(x) => x, None => 0 } }").is_empty());
    assert!(codes("fn f(b: Bool) -> Int { let x = todo(); if b { x } else { todo() } }").is_empty());
    assert!(codes("fn f() -> Int { let order = todo(); order.total }").is_empty());
    assert!(codes("fn f() -> Result<Int, Text> { let n = todo()?; Ok(n + 1) }").is_empty());
    assert_eq!(codes("fn f() -> Int { todo()? }"), vec!["E0208"]);
}

#[test]
fn two_types_of_one_name_are_one_error() {
    let shapes = "type Shape = Circle(Int) | Square\ntype Shape = Round(Int) | Flat\n";
    for f in [
        "fn f() -> Shape { Circle(1) }",
        "fn f() -> Shape { Round(1) }",
        "fn f() -> Shape { Square }",
        "fn f(s: Shape) -> Int { match s { Circle(n) => n, Square => 0 } }",
    ] {
        assert_eq!(codes(&format!("{}{}", shapes, f)), vec!["E0207"], "{}", f);
    }
}

#[test]
fn one_mistake_before_a_match_is_one_error() {
    assert_eq!(codes("fn f() -> Int { match g() { Some(x) => x, None => 0 } }"), vec!["E0202"]);
    assert_eq!(codes("fn f(o: Option<Int>) -> Int { match o { Som(x) => x, None => 0, _ => 1 } }"), vec!["E0209"]);
}

#[test]
fn record_fields_are_given_once() {
    assert_eq!(codes("type P = { x: Int }\nfn f() -> P { P { x: 1, x: 2 } }"), vec!["E0206"]);
}

#[test]
fn bad_escape_before_a_wide_character() {
    let src = "fn f() -> Text { \"\\é\" }";
    let d = check_source(src).1;
    assert_eq!(d.iter().map(|d| (d.code, &src[d.span.start..d.span.end])).collect::<Vec<_>>(), vec![("E0103", "\\é")]);
}

/// The only compile error that `tato check` does not give, as a program without a `main` is a fine library.
#[test]
fn run_without_a_main_to_run() {
    let main = |src: &str| {
        let (items, diags) = check_source(src);
        assert!(diags.is_empty(), "{:?}", diags);
        Interp::new(src, &items.unwrap()).run_main()
    };
    for (src, then) in [("", Ok(())), ("fn f() -> Int { 1 }", Ok(())), ("fn main(n: Int, t: Text) -> Unit { io.print(t) }", Err("E0406"))] {
        let src = src.replace("Unit {", "Unit uses {io} {");
        let d = main(&src).unwrap_err();
        assert_eq!((d.code, d.fixes.len()), ("E0210", 1));
        let fixed = apply(&src, &[&d.fixes[0]]).0;
        assert_eq!(main(&fixed).map(|_| ()).map_err(|d| d.code), then, "{}", fixed);
    }
}

#[test]
fn record_literal_not_parsed_in_if_head() {
    let src = "type P = { x: Int }\nfn f(b: Bool) -> P { if b { P { x: 1 } } else { P { x: 2 } } }";
    assert!(codes(src).is_empty());
}

#[test]
fn names_and_misc_type_errors() {
    let c = codes(&golden("names.tato"));
    for want in ["E0207", "E0203", "E0302", "E0206", "E0202", "E0209", "E0208", "E0602"] {
        assert!(c.contains(&want), "missing {} in {:?}", want, c);
    }
    assert_eq!(codes("fn f(a: Int) -> Int { a }\nfn g() -> Int { f(1, 2) }"), vec!["E0205"]);
}

#[test]
fn golden_json_snapshots() {
    let update = std::env::var("UPDATE_GOLDEN").is_ok();
    let cases = files("tests/golden", "tato");
    assert!(cases.len() >= 10);
    for p in cases {
        let src = fs::read_to_string(&p).unwrap();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let got = check_json(&name, &src);
        let jp = p.with_extension("json");
        if update {
            fs::write(&jp, &got).unwrap();
        }
        let want = fs::read_to_string(&jp).unwrap_or_else(|_| panic!("missing snapshot {}", jp.display()));
        assert_eq!(got, want, "snapshot mismatch for {}", name);
        assert_eq!(got, check_json(&name, &src), "non-deterministic output for {}", name);
        assert!(got.ends_with("\"ok\":false}}\n"), "golden case {} should have errors", name);
    }
}

/// The spec's own sample output, verbatim.
#[test]
fn golden_matches_spec_sample() {
    let want = concat!(
        r#"{"code":"E0301","severity":"error","slug":"effect-not-declared","message":"fn `checkout` calls `charge`, which uses `net`, but `checkout` declares no effects","file":"shop.tato","span":{"start":{"line":28,"col":3,"byte":730},"end":{"line":28,"col":33,"byte":760}},"notes":[{"message":"`charge` declares `uses {net}` here","span":{"start":{"line":23,"col":48,"byte":583},"end":{"line":23,"col":58,"byte":593}}}],"fixes":[{"title":"declare the effect on `checkout`","applicability":"safe","edits":[{"span":{"start":{"line":27,"col":72,"byte":725},"end":{"line":27,"col":72,"byte":725}},"insert":" uses {net}"}]}],"explain":"tato explain E0301"}"#,
        "\n",
        r#"{"summary":{"errors":1,"warnings":0,"ok":false}}"#,
        "\n"
    );
    assert_eq!(check_json("shop.tato", &golden("shop.tato")), want);
}

#[test]
fn fix_round_trip_for_every_safe_fix() {
    let mut n_cases = 0;
    for p in files("tests/golden", "tato") {
        let src = fs::read_to_string(&p).unwrap();
        let (_, d) = check_source(&src);
        let safe: Vec<&str> = d.iter().filter(|d| d.fixes.iter().any(|f| f.applicability == Applicability::Safe)).map(|d| d.code).collect();
        if safe.is_empty() {
            continue;
        }
        n_cases += 1;
        let (fixed, n) = fix_source(&src);
        assert!(n > 0);
        let after = check_source(&fixed).1;
        for code in &safe {
            assert!(!after.iter().any(|d| d.code == *code), "{}: {} remains after fix", p.display(), code);
        }
        assert!(after.is_empty(), "{}: not clean after fix: {:?}", p.display(), after);
        // idempotent
        assert_eq!(fix_source(&fixed), (fixed.clone(), 0));
    }
    assert!(n_cases >= 3, "expected several golden cases with safe fixes");
}

#[test]
fn every_code_has_an_explain_page() {
    let known: Vec<&str> = tato::explain::CODES.iter().map(|c| c.code).collect();
    // Every code the compiler can emit (any "E0nnn" literal in src/) has an entry.
    let mut used = std::collections::BTreeSet::new();
    for p in files("src", "rs") {
        let s = fs::read_to_string(&p).unwrap();
        let b = s.as_bytes();
        for i in 0..b.len().saturating_sub(6) {
            if b[i] == b'"' && b[i + 1] == b'E' && b[i + 2..i + 6].iter().all(|c| c.is_ascii_digit()) && b[i + 6] == b'"' {
                used.insert(s[i + 1..i + 6].to_string());
            }
        }
    }
    assert!(used.len() >= 30, "{:?}", used);
    for c in &used {
        assert!(known.contains(&c.as_str()), "code {} has no explain page", c);
    }
    for c in tato::explain::CODES {
        assert!(used.contains(c.code), "explain page {} is for a code nothing emits", c.code);
        assert!(c.text.len() > 40 && !c.slug.is_empty());
        let r = tato::explain::render(c.code).unwrap();
        // docs/explain/<code>.md mirrors the embedded text exactly.
        let doc =
            fs::read_to_string(root().join("docs/explain").join(format!("{}.md", c.code))).unwrap_or_else(|_| panic!("missing docs/explain/{}.md", c.code));
        assert_eq!(doc, r, "docs/explain/{}.md is stale; regenerate with `tato explain {}`", c.code, c.code);
        // code ranges
        let range = &c.code[..3];
        assert!(["E01", "E02", "E03", "E04", "E05", "E06", "E07"].contains(&range));
    }
}

#[test]
fn glob_matching() {
    use tato::check::glob_match;
    assert!(glob_match("price_*", "price_total"));
    assert!(glob_match("*", "x"));
    assert!(glob_match("a?c", "abc"));
    assert!(!glob_match("a?c", "abbc"));
    assert!(!glob_match("price_*", "checkout"));
}

fn run_main_err(src: &str) -> Result<String, tato::diag::Diag> {
    let (items, diags) = check_source(src);
    assert!(diags.is_empty(), "{:?}", diags);
    let items = items.unwrap();
    Interp::new(src, &items).run_main().map(|v| v.to_string())
}

#[test]
fn decreases_lets_a_shrinking_recursion_run() {
    let src = "fn sum(l: List<Int>, i: Int) -> Int\n  requires i >= 0\n  decreases list.len(l) - i\n{ match list.get(l, i) { None => 0, Some(x) => x + sum(l, i + 1) } }\nfn main() -> Int { sum([1, 2, 3], 0) }";
    assert_eq!(run_main_err(src).unwrap(), "6");
}

#[test]
fn decreases_names_the_first_call_that_does_not_shrink() {
    let src = "fn count(n: Int) -> Int decreases n { if n == 0 { 0 } else { count(n) } }\nfn main() -> Int { count(3) }";
    let d = run_main_err(src).unwrap_err();
    assert_eq!(d.code, "E0409");
    assert!(d.message.contains("`decreases n` of `count` did not get smaller: it was 3 before this call and is 3 in it"), "{}", d.message);
    assert!(d.notes[0].0.contains("recursive call here with n = 3"), "{:?}", d.notes);
    // and not after 10000 calls
    assert!(!d.message.contains("too deep"));
}

#[test]
fn decreases_stays_at_or_above_zero() {
    let d = run_main_err("fn f(n: Int) -> Int decreases n { if n == 0 { 0 } else { f(n - 2) } }\nfn main() -> Int { f(3) }").unwrap_err();
    assert_eq!(d.code, "E0409");
    assert!(d.message.contains("is -1, below zero"), "{}", d.message);
}

#[test]
fn decreases_checks_mutual_recursion() {
    let ok = "fn even(n: Int) -> Bool decreases n { if n == 0 { true } else { odd(n - 1) } }\nfn odd(n: Int) -> Bool decreases n { if n == 0 { false } else { even(n - 1) } }\nfn main() -> Bool { even(10) }";
    assert_eq!(run_main_err(ok).unwrap(), "true");
    let bad = "fn even(n: Int) -> Bool decreases n { if n == 0 { true } else { odd(n) } }\nfn odd(n: Int) -> Bool { even(n) }\nfn main() -> Bool { even(4) }";
    assert_eq!(run_main_err(bad).unwrap_err().code, "E0409");
}

#[test]
fn decreases_does_not_trip_on_calls_that_are_not_nested() {
    let src = "fn f(n: Int) -> Int decreases n { n }\nfn main() -> Int { f(1) + f(5) + f(f(3)) }";
    assert_eq!(run_main_err(src).unwrap(), "9");
}

#[test]
fn decreases_is_checked_statically() {
    assert_eq!(codes("fn f(n: Int) -> Int decreases true { n }"), vec!["E0408"]);
    assert_eq!(codes("fn t() -> Int uses {time} { time.now() }\nfn f(n: Int) -> Int decreases t() { n }"), vec!["E0402"]);
    assert_eq!(codes("fn f(n: Int) -> Int uses {forever} decreases n { f(n) }"), vec!["E0410"]);
    assert_eq!(codes("fn f(n: Int) -> Int decreases n requires n >= 0 ensures result >= 0 { n }"), Vec::<&str>::new());
}

#[test]
fn forever_is_an_effect_that_callers_must_declare() {
    let loopy = "fn serve(n: Int) -> Int uses {forever} { serve(n + 1) }\n";
    assert_eq!(codes(&format!("{}fn main() -> Int {{ serve(0) }}", loopy)), vec!["E0301"]);
    assert!(codes(&format!("{}fn main() -> Int uses {{forever}} {{ serve(0) }}", loopy)).is_empty());
}

#[test]
fn decreases_shows_in_view() {
    let src = "fn f(n: Int) -> Int decreases n { if n == 0 { 0 } else { f(n - 1) } }\nfn main() -> Int { f(3) }";
    let (items, diags) = check_source(src);
    assert!(diags.is_empty());
    assert!(tato::view::render(src, &items.unwrap(), false).contains("decreases n"));
}
