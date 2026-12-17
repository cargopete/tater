//! Every compile error has a fix, and the fixes work.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use support::{programs, root, Rng};
use tato::diag::{Applicability, Diag};
use tato::fix::{apply, fix, once};
use tato::{check_source, explain};

/// Errors that only exist at run time. There is no text to correct, only a value or a decision that was wrong.
const NO_FIX: [&str; 9] = ["E0403", "E0404", "E0405", "E0406", "E0407", "E0703", "E0603", "E0507", "E0211"];

fn broken() -> Vec<(String, String)> {
    programs("tests/fixeval").into_iter().filter(|(p, _)| !p.ends_with(".fixed.tato")).collect()
}

/// One pass of the best fix for each error turns `e0101_x.tato` into `e0101_x.fixed.tato`, which has no errors.
#[test]
fn broken_programs_come_out_as_expected() {
    let cases = broken();
    assert!(cases.len() >= 50);
    let mut seen = BTreeSet::new();
    for (path, src) in &cases {
        let diags = check_source(src).1;
        let code = path.rsplit('/').next().unwrap()[..5].to_uppercase();
        assert!(diags.iter().any(|d| d.code == code), "{} is not about {}: {:?}", path, code, diags);
        let got = apply(src, &diags.iter().filter_map(|d| d.fixes.first()).collect::<Vec<_>>()).0;
        let want = root().join(path.replace(".tato", ".fixed.tato"));
        if std::env::var("UPDATE_GOLDEN").is_ok() {
            fs::write(&want, &got).unwrap();
        }
        assert_eq!(got, fs::read_to_string(&want).unwrap_or_default(), "{}", path);
        assert_eq!(check_source(&got).1.len(), 0, "{} still has errors after one pass:\n{}", path, got);
        seen.insert(code);
    }
    // E0210 is for `tato run` alone, and is tested with it.
    let missing: Vec<&str> = explain::CODES.iter().map(|c| c.code).filter(|c| !NO_FIX.contains(c) && *c != "E0210" && !seen.contains(*c)).collect();
    assert_eq!(missing, Vec::<&str>::new(), "codes without a case in tests/fixeval");
}

/// What every list of diagnostics has to live up to, whatever the program.
fn assert_sound(src: &str, diags: &[Diag]) {
    let parsed = tato::parser::parse(src);
    let fits = |s: tato::diag::Span| s.start <= s.end && src.get(s.start..s.end).is_some();
    for d in diags {
        let what = || format!("{} {} in:\n{}", d.code, d.message, src);
        assert!(fits(d.span) && d.notes.iter().all(|n| fits(n.1)), "span out of place: {}", what());
        assert!((1..=3).contains(&d.fixes.len()), "{} fixes for {}", d.fixes.len(), what());
        for f in &d.fixes {
            if f.applicability == Applicability::Safe {
                for e in &f.edits {
                    assert!(!e.insert.contains("uses {"), "safe fix grants effects: {:?}", f);
                    assert!(!["fn", "tool", "type", "machine", "rule", "test"].contains(&e.insert.trim()), "safe fix replaces item keyword: {:?}", f);
                    if let Ok(items) = &parsed {
                        for item in items {
                            if let tato::ast::Item::Fn(fun) = item {
                                for ty in std::iter::once(&fun.ret).chain(fun.params.iter().map(|p| &p.ty)) {
                                    assert!(!(e.span.start < ty.span.end && e.span.end > ty.span.start), "safe fix edits signature: {:?}", f);
                                }
                                if let Some(u) = &fun.uses {
                                    assert!(
                                        e.insert.is_empty() || e.span.start < u.span.start || e.span.start >= u.span.end,
                                        "safe fix inserts in uses: {:?}",
                                        f
                                    );
                                }
                            }
                        }
                    }
                }
            }
            let mut edits = f.edits.clone();
            edits.sort_by_key(|e| (e.span.start, e.span.end));
            assert!((!edits.is_empty() || NO_FIX.contains(&d.code)) && !f.title.is_empty(), "empty fix for {}", what());
            assert!(edits.iter().all(|e| fits(e.span)), "edit out of place: {:?} for {}", f, what());
            assert!(edits.windows(2).all(|w| w[0].span.end <= w[1].span.start), "edits overlap: {:?} for {}", f, what());
        }
    }
}

/// Every error is mended in a copy of the file, so this is where it would show if that were done without measure.
#[test]
fn a_big_file_full_of_errors_does_not_take_for_ever() {
    let lines = |line: fn(usize) -> String| (0..500).map(line).collect::<String>();
    let list = |one: fn(usize) -> String| (0..500).map(one).collect::<Vec<_>>().join(", ");
    let chain = format!("machine M {{\n  states {}S500\n  initial S0\n  final S500\n", (0..500).map(|i| format!("S{}, ", i)).collect::<String>());
    let calls = lines(|i| format!("fn f{}() -> Unit uses {{io}} {{ f{}() }}\n", i + 1, i));
    for (what, src) in [
        ("syntax", lines(|i| format!("fn f{}(x: Int) -> Int {{ return x; }}\n", i))),
        ("names", lines(|i| format!("fn f{}(x: Int) -> Int {{ g{}(x) }}\n", i, i))),
        ("types", lines(|i| format!("fn f{}(x: Int) -> Int {{ x + \"a\" }}\n", i))),
        ("effects", lines(|i| format!("fn f{}() -> Unit {{ io.print(\"x\") }}\n", i))),
        ("states", format!("{}{}  never S0 ~> S500\n}}\n", chain, lines(|i| format!("  on e{}: S{} -> S{}\n", i, i, i + 1)))),
        ("loose states", format!("machine M {{\n  states {}S2000\n  initial S0\n  final S0\n}}\n", (0..2000).map(|i| format!("S{}, ", i)).collect::<String>())),
        ("fns of one name", lines(|i| format!("fn f(x: Int) -> Int {{ x + {} }}\n", i))),
        ("tests of one name", "test \"t\" { assert(true) }\n".repeat(2000)),
        ("fields", format!("type R = {{ {} }}\nfn r() -> R {{ R {{ {} }} }}\n", list(|i| format!("field{}: Int", i)), list(|i| format!("feild{}: 1", i)))),
        ("rule", format!("fn f0() -> Unit uses {{io}} {{ io.print(\"x\") }}\n{}rule \"quiet\": forbid effect io in \"f*\"\n", calls)),
    ] {
        let start = std::time::Instant::now();
        let diags = check_source(&src).1;
        assert_sound(&src, &diags);
        let least = if what == "states" { 1 } else { 100 };
        assert!(diags.len() >= least, "{} errors in {}", diags.len(), what);
        assert!(start.elapsed().as_secs() < 20, "{} took {:?}", what, start.elapsed());
    }
}

fn counts(diags: &[Diag]) -> BTreeMap<(&str, &str), usize> {
    let mut m = BTreeMap::new();
    diags.iter().for_each(|d| *m.entry((d.code, d.message.as_str())).or_default() += 1);
    m
}

/// `safe` is a promise: the error goes away and no other comes in its place.
fn assert_safe_fixes_hold(src: &str, diags: &[Diag]) -> usize {
    let before = counts(diags);
    let mut n = 0;
    for d in diags {
        for f in d.fixes.iter().filter(|f| f.applicability == Applicability::Safe) {
            n += 1;
            let fixed = apply(src, &[f]).0;
            let left = check_source(&fixed).1;
            let after = counts(&left);
            let key = (d.code, d.message.as_str());
            let what = || format!("`{}` for {} {}\n{}\n---- gives\n{}\n{:?}", f.title, d.code, d.message, src, fixed, after);
            assert!(after.get(&key).unwrap_or(&0) < &before[&key], "still there after {}", what());
            assert!(after.iter().all(|(k, n)| before.get(k).unwrap_or(&0) >= n), "new error after {}", what());
        }
    }
    n
}

#[test]
fn safe_fixes_remove_their_error_and_add_none() {
    let mut n = 0;
    for (_, src) in broken().iter().chain(&programs("tests/golden")).chain(&programs("examples")) {
        let diags = check_source(src).1;
        assert_sound(src, &diags);
        n += assert_safe_fixes_hold(src, &diags);
    }
    assert!(n > 50, "only {} safe fixes tried", n);
}

/// A page says what kind of fix to expect, or that there is none and why.
#[test]
fn explain_pages_tell_of_the_fixes() {
    let mut levels: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (_, src) in broken().iter().chain(&programs("tests/golden")).chain(&programs("examples")) {
        for d in check_source(src).1 {
            levels.entry(d.code).or_default().extend(d.fixes.iter().map(|f| f.applicability.as_str()));
        }
    }
    for c in explain::CODES {
        assert_eq!(c.text.contains("There is no mechanical fix"), NO_FIX.contains(&c.code), "{}", c.code);
        for level in levels.get(c.code).into_iter().flatten() {
            assert!(c.text.contains(&format!("`{}`", level)), "{} has a {} fix and its page does not say so", c.code, level);
        }
    }
}

/// Damages `src` the way slips do: a word lost, doubled, swapped, replaced or misspelt, or the end cut off.
fn damage(src: &str, words: &[String], rng: &mut Rng) -> String {
    let toks: Vec<_> = tato::lexer::lex(src).unwrap().into_iter().filter(|t| t.span.start < t.span.end).map(|t| t.span).collect();
    let i = rng.below(toks.len() - 1);
    let (a, b) = (toks[i], toks[i + 1]);
    let word = &src[a.start..a.end];
    match rng.below(6) {
        0 => format!("{}{}", &src[..a.start], &src[a.end..]),
        1 => format!("{}{} {}", &src[..a.end], word, &src[a.end..]),
        2 => format!("{}{}{}{}{}", &src[..a.start], &src[b.start..b.end], &src[a.end..b.start], word, &src[b.end..]),
        3 => format!("{}{}{}", &src[..a.start], rng.pick(words), &src[a.end..]),
        4 if word.len() > 2 && word.is_ascii() => format!("{}{}{}", &src[..a.start + 1], &word[2..], &src[a.end..]),
        _ => src[..a.end].to_string(),
    }
}

/// Whatever is wrong with a program, there is a fix for it that can be applied, and `tato fix` can be left to it.
#[test]
fn damaged_programs_can_be_mended() {
    let env = |name: &str, or: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let rounds = env("FUZZ_ROUNDS", 300);
    let whole: Vec<String> = ["examples", "tests/golden", "tests/fixeval"].iter().flat_map(|d| programs(d)).map(|p| p.1).collect();
    let whole: Vec<&String> = whole.iter().filter(|s| s.len() < 4000 && check_source(s).1.is_empty()).collect();
    let words: Vec<String> = whole.iter().flat_map(|s| support::token_texts(s)).collect();
    let mut rng = Rng(env("FUZZ_SEED", 19));
    let (mut broken, mut in_one, mut in_the_end, mut safe) = (0, 0, 0, 0);
    for _ in 0..rounds {
        let mut src = rng.pick(&whole).to_string();
        for _ in 0..1 + rng.below(3) {
            if tato::lexer::lex(&src).is_ok_and(|t| t.len() > 4) {
                src = damage(&src, &words, &mut rng);
            }
        }
        let diags = std::panic::catch_unwind(|| check_source(&src).1).unwrap_or_else(|_| panic!("the compiler panicked on:\n{}", src));
        if diags.is_empty() {
            continue;
        }
        broken += 1;
        assert_sound(&src, &diags);
        safe += assert_safe_fixes_hold(&src, &diags);
        in_one += check_source(&once(&src, &diags, Applicability::Suggested).0).1.is_empty() as usize;
        in_the_end += check_source(&fix(&src, Applicability::Suggested).0).1.is_empty() as usize;
    }
    println!("{} damaged programs: {} clean after one pass, {} after `tato fix --suggested`; {} safe fixes held", broken, in_one, in_the_end, safe);
    // Capability and signature changes now require review, so clean-check rates are measurements only.
    assert!(safe > 0 && in_one > 0 && in_the_end >= in_one);
}

#[test]
#[ignore = "measurement over recorded programs: TATO_SAMPLES=file.jsonl cargo test --release --test fixits -- --ignored --nocapture"]
fn rates_on_recorded_programs() {
    let path = std::env::var("TATO_SAMPLES").expect("TATO_SAMPLES");
    let (mut broken, mut panics, mut in_one, mut with_holes, mut in_the_end, mut errors) = (0, 0, 0, 0, 0, 0);
    let mut left: BTreeMap<String, usize> = BTreeMap::new();
    let holes = |src: &str| src.matches("todo()").count();
    for line in fs::read_to_string(path).unwrap().lines() {
        let r: serde_json::Value = serde_json::from_str(line).unwrap();
        if r["condition"] != "free" || r["finished"] != true {
            continue;
        }
        let src = r["program"].as_str().unwrap();
        let Ok(diags) = std::panic::catch_unwind(|| check_source(src).1) else {
            (broken, panics) = (broken + 1, panics + 1);
            continue;
        };
        if diags.is_empty() {
            continue;
        }
        broken += 1;
        errors += diags.len();
        let mended = once(src, &diags, Applicability::Suggested).0;
        let after = check_source(&mended).1;
        in_one += after.is_empty() as usize;
        with_holes += (after.is_empty() && holes(&mended) > holes(src)) as usize;
        let show = |d: &Diag| format!("{} {}", d.code, d.message);
        if std::env::var("SHOW").is_ok() && !after.is_empty() {
            println!("==== {} {}\n{}\n---- after one pass\n{}", r["task"], r["seed"], src, mended);
            after.iter().for_each(|d| println!("     {}", show(d)));
        }
        let end = check_source(&fix(src, Applicability::Suggested).0).1;
        in_the_end += end.is_empty() as usize;
        end.iter().for_each(|d| *left.entry(show(d)).or_default() += 1);
    }
    println!("{} broken programs, {} errors, {} panics", broken, errors, panics);
    println!("{} clean after one pass, {} of them with a `todo()` left to fill", in_one, with_holes);
    println!("{} clean after `tato fix --suggested`", in_the_end);
    println!("{:#?}", left);
}

#[test]
fn effect_grants_require_explicit_permission() {
    let src = "fn greet() -> Unit { io.print(\"hello\") }";
    let (_, ds) = tato::check_source(src);
    assert!(ds.iter().flat_map(|d| &d.fixes).any(|f| f.applicability == tato::diag::Applicability::Grant && f.effects.contains(&"io".to_string())));
    assert_eq!(tato::fix::fix(src, tato::diag::Applicability::Safe).0, src);
    assert_eq!(tato::fix::fix_granted(src, tato::diag::Applicability::Safe, &["net"]).0, src);
    let (fixed, log) = tato::fix::fix_granted(src, tato::diag::Applicability::Safe, &["io"]);
    assert!(!log.is_empty());
    assert!(tato::check_source(&fixed).1.is_empty());
}

#[test]
fn suggested_fixes_preserve_return_types() {
    let src = "fn answer() -> Int { \"hello\" }";
    let fixed = tato::fix::fix(src, tato::diag::Applicability::Suggested).0;
    assert!(fixed.contains("-> Int"));
}
