//! The JIT against the interpreter, which is the reference: same values, same output, same diagnostics.
//!
//! `TATO_FUZZ=20000 cargo test --release --features jit --test jit random_programs -- --nocapture` runs a longer
//! fuzz, and `TATO_FUZZ=41..42` only program 41.
#![cfg(feature = "jit")]

use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use tato::ast::Item;
use tato::diag::{render_json, Diag};
use tato::interp::{Interp, Native, Value};
use tato::jit::Jit;
use tato::{check_source, fix_source, run_tests_with};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            tato_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "tato") {
            out.push(p);
        }
    }
    out.sort();
}

fn parse(src: &str) -> Vec<Item> {
    let (items, diags) = check_source(src);
    assert!(diags.is_empty(), "does not check: {}\n{}", render_json(&diags, "t.tato", src), src);
    items.unwrap()
}

fn show(src: &str, d: &Diag) -> String {
    render_json(std::slice::from_ref(d), "t.tato", src)
}

/// Everything observable about a program: `main`'s value or diagnostic, its output, and each test's outcome.
#[derive(Debug, PartialEq)]
struct Observed {
    main: Result<Value, String>,
    output: Vec<String>,
    tests: Vec<(String, Result<(), String>)>,
}

fn observe(src: &str, items: &[Item], native: Option<&dyn Native>) -> Observed {
    let mut i = Interp::new(src, items);
    i.native = native;
    let main = i.run_main().map_err(|d| show(src, &d));
    let tests = run_tests_with(src, items, native).into_iter().map(|t| (t.name, t.result.map_err(|d| show(src, &d)))).collect();
    Observed { main, output: i.output, tests }
}

/// Runs `src` on both engines and returns what they agree on, with the JIT that ran it.
fn agree(src: &str) -> (Observed, Jit) {
    let items = parse(src);
    let jit = Jit::compile(src, &items).unwrap();
    let want = observe(src, &items, None);
    let got = observe(src, &items, Some(&jit));
    assert_eq!(got, want, "the engines disagree on:\n{}", src);
    (want, jit)
}

/// As `agree`, for programs that must run natively from end to end.
fn agree_native(src: &str) -> Observed {
    let (seen, jit) = agree(src);
    for f in jit.report() {
        assert!(f.native.is_ok(), "`{}` is not native: {:?}\n{}", f.name, f.native, src);
    }
    assert!(jit.calls() > 0, "nothing ran natively:\n{}", src);
    seen
}

#[test]
fn every_program_in_the_repo() {
    let mut files = vec![];
    for dir in ["examples", "tests/golden", "tests/runtime"] {
        tato_files(&root().join(dir), &mut files);
    }
    let mut ran = 0;
    for p in &files {
        // Golden programs are broken on purpose; the repairable ones run once repaired.
        let src = fix_source(&std::fs::read_to_string(p).unwrap()).0;
        if check_source(&src).1.is_empty() {
            agree(&src);
            ran += 1;
        }
    }
    assert!(files.len() >= 20 && ran >= 8, "{} files, {} ran", files.len(), ran);
}

#[test]
fn the_flag_changes_nothing_you_can_see() {
    let mut files = vec![];
    for dir in ["examples", "tests/golden", "tests/runtime"] {
        tato_files(&root().join(dir), &mut files);
    }
    let run = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).output().unwrap();
        (o.status.code(), String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap())
    };
    for p in &files {
        let p = p.to_str().unwrap();
        for cmd in [vec!["run", p], vec!["test", p], vec!["test", p, "--json"]] {
            let mut jit = cmd.clone();
            jit.push("--jit");
            assert_eq!(run(&jit), run(&cmd), "{:?}", cmd);
        }
    }
}

#[test]
fn jit_command_explains_what_stays_interpreted() {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(["jit", "examples/nuthatch/indexer.tato"]).current_dir(root()).output().unwrap();
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(o.status.success());
    assert!(out.contains("native  notional ("), "{}", out);
    assert!(out.contains("interp  remaining: parameter `o` has type `Order`, which needs a heap (indexer.tato:"), "{}", out);
    assert!(out.ends_with("5 of 49 functions compile to native code\n"), "{}", out);
}

const MIN: &str = "(-9223372036854775807 - 1)";
const MAX: &str = "9223372036854775807";

#[test]
fn arithmetic_edges() {
    let cases = [
        // (body over a and b, a, b)
        ("a + b", MAX, "1"),
        ("a + b", MIN, "-1"),
        ("a + b", MAX, MIN),
        ("a - b", MIN, "1"),
        ("a - b", "0", MIN),
        ("a - b", "-1", MIN),
        ("a * b", "3037000500", "3037000500"),
        ("a * b", "3037000499", "3037000499"),
        ("a * b", MIN, "-1"),
        ("a * b", "-1", MIN),
        ("a * b", "4294967296", "-2147483648"),
        ("a * b", "4294967296", "2147483648"),
        ("a / b", MIN, "-1"),
        ("a / b", MIN, "1"),
        ("a / b", "7", "0"),
        ("a / b", "-7", "2"),
        ("a / b", "7", "-2"),
        ("a / b", "0", "0"),
        ("a / 0", "5", "1"),
        ("a / -1", MIN, "1"),
        ("a / -1", "5", "1"),
        ("a / 10", MIN, "1"),
        ("-a", MIN, "0"),
        ("-a", MAX, "0"),
        ("--a", "5", "0"),
        ("a + b * a - b / a", "3", "4"),
    ];
    let mut src = String::from("fn main() -> Int { 0 }\n");
    for (i, (body, a, b)) in cases.iter().enumerate() {
        write!(src, "fn f{i}(a: Int, b: Int) -> Int {{ {body} }}\ntest \"{i}\" {{ assert(f{i}({a}, {b}) == 424242) }}\n").unwrap();
        // The value itself, so that a wrong result shows up and not only a wrong trap.
        write!(src, "test \"{i} value\" {{ wants{i}(f{i}({a}, {b})) }}\nfn wants{i}(got: Int) -> Unit requires got == 424242 {{ () }}\n").unwrap();
    }
    let seen = agree_native(&src);
    let count = |s: &str| seen.tests.iter().filter(|(_, r)| r.as_ref().is_err_and(|e| e.contains(s))).count();
    assert_eq!((count("integer overflow"), count("division by zero")), (2 * 11, 2 * 3));
    assert!(seen.tests.iter().any(|(_, r)| r.as_ref().is_err_and(|e| e.contains("called here with got = -3"))), "-7 / 2 truncates towards zero");
}

#[test]
fn comparisons_and_short_circuits() {
    let mut src = String::from(
        "fn main() -> Unit uses {io} { () }\n\
         fn boom() -> Bool { 1 / 0 == 0 }\n\
         fn and(a: Bool) -> Bool { a && boom() }\n\
         fn or(a: Bool) -> Bool { a || boom() }\n\
         fn unit(a: Int) -> Bool { { assert(a > 0); () } == () }\n\
         fn bools(a: Bool, b: Bool) -> Bool { a == b }\n\
         fn show(a: Int, b: Int) -> Int { (if a < b { 1 } else { 0 }) + (if a <= b { 2 } else { 0 }) + (if a > b { 4 } else { 0 })\n\
           + (if a >= b { 8 } else { 0 }) + (if a == b { 16 } else { 0 }) + (if a != b { 32 } else { 0 }) }\n\
         fn is(got: Int, want: Int) -> Unit requires got == want { () }\n",
    );
    for (i, call) in ["and(false)", "and(true)", "or(true)", "or(false)", "unit(1)", "unit(0)", "bools(true, true)", "bools(true, false)"].iter().enumerate() {
        writeln!(src, "test \"{i}\" {{ assert({call}) }}").unwrap();
    }
    for a in [MIN, "-1", "0", "1", MAX] {
        for b in [MIN, "-1", "0", "1", MAX] {
            writeln!(src, "test \"{a} {b}\" {{ is(show({a}, {b}), 0) }}").unwrap();
        }
    }
    let (seen, jit) = agree(&src);
    assert!(jit.calls() >= 33);
    let passed: Vec<&str> = seen.tests.iter().filter(|(_, r)| r.is_ok()).map(|(n, _)| n.as_str()).collect();
    assert_eq!(passed, ["2", "4", "6"]);
}

#[test]
fn enums_and_machine_states() {
    let (seen, jit) = agree(
        "type Dir = Left | Right | Up | Down\n\
         machine Light { states Red, Green, Amber initial Red final Amber on go: Red -> Green on slow: Green -> Amber }\n\
         fn turn(d: Dir) -> Dir { match d { Left => Up, Up => Right, Right => Dir.Down, Down => Left } }\n\
         fn twice(d: Dir) -> Dir { turn(turn(d)) }\n\
         fn first(d: Dir) -> Int { match d { Up => 1, Up => 2, _ => 3, Down => 4 } }\n\
         fn next(l: Light) -> Light { match l { Red => Light.Green, Green => Amber, Amber => Red } }\n\
         fn same(a: Light, b: Light) -> Bool { a == b }\n\
         fn lit(l: Light) -> Bool requires l != Amber { match 1 { _ => l == Green } }\n\
         fn main() -> Unit uses {io} {\n\
           io.print(twice(Left)); io.print(twice(Right)); io.print(first(Up)); io.print(first(Down)); io.print(next(next(Red)));\n\
           io.print(same(next(Red), Green)); io.print(lit(Green)); io.print(lit(Amber))\n\
         }\n",
    );
    assert_eq!(seen.output, ["Right", "Left", "1", "3", "Amber", "true", "true"]);
    assert!(seen.main.unwrap_err().contains("called here with l = Amber"));
    assert_eq!(jit.calls(), 10);
}

#[test]
fn contracts_report_the_call_and_the_values() {
    let seen = agree_native(
        "fn half(n: Int, even: Bool) -> Int requires n >= 0 requires even ensures result * 2 == n ensures result < 50 { n / 2 }\n\
         fn relay(n: Int, even: Bool) -> Int { 1 + half(n, even) }\n\
         fn down(n: Int, even: Bool) -> Int requires n > 1 { if even { down(n - 1, even) } else { half(n, true) } }\n\
         fn shadow(result: Int) -> Int ensures result == 1 { let result = result + 1; result }\n\
         fn main() -> Int { relay(6, true) }\n\
         test \"first requires\" { assert(relay(-2, true) == 0) }\n\
         test \"second requires\" { assert(relay(2, false) == 0) }\n\
         test \"first ensures\" { assert(relay(7, true) == 0) }\n\
         test \"second ensures\" { assert(relay(100, true) == 0) }\n\
         test \"requires in a loop\" { assert(down(5, true) == 0) }\n\
         test \"requires on loop entry\" { assert(down(0, true) == 0) }\n\
         test \"ensures at the end of a loop\" { assert(down(7, false) == 0) }\n\
         test \"result shadows a parameter\" { assert(shadow(0) == 1) }\n\
         test \"result is the last binding\" { assert(shadow(1) == 1) }\n",
    );
    assert_eq!(seen.main, Ok(Value::Int(4)));
    let failed = |n: &str| seen.tests.iter().find(|(t, _)| t == n).unwrap().1.clone().unwrap_err();
    assert!(failed("first requires").contains("called here with n = -2, even = true"));
    assert!(failed("second ensures").contains("called here with n = 100, even = true; result = 50"));
    assert!(failed("requires in a loop").contains("called here with n = 1, even = true"));
}

/// As many parameters as a signature may have: some are passed on the stack, and a failed `ensures` reports them all.
#[test]
fn sixteen_parameters() {
    let join = |sep: &str, f: &dyn Fn(usize) -> String| (0..16).map(f).collect::<Vec<_>>().join(sep);
    let params = join(", ", &|i| format!("p{i}: {}", ["Int", "Bool", "Dir"][i % 3]));
    // Each has a weight of its own, so that mixing up two of them shows.
    let sum = join(" + ", &|i| match i % 3 {
        0 => format!("p{i} * {}", 1 << i),
        1 => format!("(if p{i} {{ {} }} else {{ 0 }})", 1 << i),
        _ => format!("(match p{i} {{ Up => 0, Down => {} }})", 1 << i),
    });
    let same = join(", ", &|i| if i == 0 { "p0 - 1".into() } else { format!("p{i}") });
    let args = |first: i64, last: i64| {
        join(", ", &|i| match (i, i % 3) {
            (0, _) => first.to_string(),
            (15, _) => last.to_string(),
            (_, 0) => i.to_string(),
            (_, 1) => (i % 2 == 0).to_string(),
            _ => ["Up", "Down"][i % 2].to_string(),
        })
    };
    let seen = agree_native(&format!(
        "type Dir = Up | Down\n\
         fn all({params}) -> Int requires p0 < 100 ensures result < 1000000 {{ if p0 > 3 {{ 1 + all({same}) }} else {{ {sum} }} }}\n\
         fn main() -> Int {{ all({}) }}\n\
         test \"requires\" {{ assert(all({}) == 0) }}\n\
         test \"ensures\" {{ assert(all({}) == 0) }}\n",
        args(50, 15),
        args(100, 15),
        args(3, 1000),
    ));
    assert!(seen.main.is_ok());
    let failed = |i: usize| seen.tests[i].1.clone().unwrap_err();
    assert!(failed(0).contains("p0 = 100, p1 = false, p2 = Up, p3 = 3"), "{}", failed(0));
    assert!(failed(1).contains("p13 = false, p14 = Up, p15 = 1000; result = 32"), "{}", failed(1));
}

/// Interpreted and native frames draw on one budget; tail calls reuse their frame.
#[test]
fn recursion_limit_is_exact() {
    let mut src = String::from(
        "fn main() -> Int { 0 }\n\
         fn count(n: Int) -> Int { if n == 0 { 0 } else { 1 + count(n - 1) } }\n\
         fn loop(n: Int, acc: Int) -> Int { if n == 0 { acc } else { loop(n - 1, acc + 1) } }\n\
         fn ping(n: Int) -> Int { if n == 0 { 0 } else { pong(n - 1) } }\n\
         fn pong(n: Int) -> Int { if n == 0 { 1 } else { ping(n - 1) } }\n\
         fn in_contract(n: Int) -> Int requires loop(n, 0) == n ensures count(n) == n { n }\n\
         fn mixed(k: Int, n: Int) -> Int uses {io} { if k == 0 { io.print(n); count(n) + loop(n, 0) } else { mixed(k - 1, n) } }\n\
",
    );
    for n in 9_998..=10_002 {
        for f in ["count({n}) == {n}", "loop({n}, 0) == {n}", "ping({n}) >= 0", "in_contract({n}) == {n}"] {
            let call = f.replace("{n}", &n.to_string());
            writeln!(src, "test \"{call}\" {{ assert({call}) }}").unwrap();
        }
        writeln!(src, "test \"mixed {n}\" {{ assert(mixed(5000, {n} - 5000) >= 0) }}").unwrap();
    }
    let (seen, _) = agree(&src);
    let ok = |n: &str| seen.tests.iter().find(|(t, _)| t == n).unwrap().1.is_ok();
    assert!(ok("count(10000) == 10000") && !ok("count(10001) == 10001"));
    assert!(ok("loop(10000, 0) == 10000") && ok("loop(10001, 0) == 10001"));
    assert!(ok("mixed 9999") && ok("mixed 10000"));
}

#[test]
fn million_tail_calls() {
    let (seen, jit) = agree(
        "fn loop(n: Int, acc: Int) -> Int { if n == 0 { acc } else { loop(n - 1, acc + n) } }\n\
         fn ping(n: Int) -> Int { if n == 0 { 0 } else { pong(n - 1) } }\n\
         fn pong(n: Int) -> Int { if n == 0 { 1 } else { ping(n - 1) } }\n\
         fn main() -> Int { loop(1000000, 0) + ping(1000000) }",
    );
    assert_eq!(seen.main, Ok(Value::Int(500000500000)));
    assert!(jit.function("loop").is_some());
}

#[test]
fn control_flow_that_never_returns() {
    let seen = agree_native(
        "fn a(n: Int) -> Int { if n > 0 { todo() } else { n } }\n\
         fn b(n: Int) -> Int { let x = todo(); x + n }\n\
         fn c(n: Int) -> Int { let x: Int = if n > 0 { todo() } else { todo() }; x }\n\
         fn d(n: Int) -> Bool { n > 0 && todo() }\n\
         fn e(n: Int) -> Int { 1 + a(todo()) + n }\n\
         fn f(n: Int) -> Int requires todo() { n }\n\
         fn g(n: Int) -> Int ensures todo() { n }\n\
         fn h(n: Int) -> Unit { assert(if n > 0 { true } else { todo() }) }\n\
         fn main() -> Int { a(-3) }\n\
         test \"a\" { assert(a(1) == 0) }\n\
         test \"b\" { assert(b(1) == 0) }\n\
         test \"c\" { assert(c(1) == 0) }\n\
         test \"d\" { assert(d(0)) }\n\
         test \"d todo\" { assert(d(1)) }\n\
         test \"e\" { assert(e(1) == 0) }\n\
         test \"f\" { assert(f(1) == 0) }\n\
         test \"g\" { assert(g(1) == 0) }\n\
         test \"h\" { h(1) }\n\
         test \"h todo\" { h(0) }\n",
    );
    assert_eq!(seen.main, Ok(Value::Int(-3)));
    assert_eq!(seen.tests.iter().filter(|(_, r)| r.as_ref().is_err_and(|e| e.contains("reached `todo()`"))).count(), 8);
}

/// Outside the subset means interpreted, for the function and for everything that calls it.
#[test]
fn unsupported_functions_fall_back_with_a_reason() {
    let deep = format!("{}1", "1 + ".repeat(500));
    let large = format!("{}1", "{ let x = 1; x }; ".repeat(2000));
    let params = (0..17).map(|i| format!("p{i}: Int")).collect::<Vec<_>>().join(", ");
    let src = format!(
        "type P = {{ x: Int }}\n\
         type S = One(Int) | Zero\n\
         machine M {{ states Aa, Bb initial Aa final Bb on go: Aa -> Bb }}\n\
         fn record(p: P) -> Int {{ p.x }}\n\
         fn makes_record(n: Int) -> Int {{ record(P {{ x: n }}) }}\n\
         fn literal(n: Int) -> Int {{ P {{ x: n }}.x }}\n\
         fn payload(n: Int) -> Bool {{ One(n) == Zero }}\n\
         fn option(n: Int) -> Int {{ match Some(n) {{ Some(x) => x, None => 0 }} }}\n\
         fn length(n: Int) -> Int {{ text.len(\"abc\") + n }}\n\
         fn event(m: M) -> Bool {{ is_ok(M.go(m)) }}\n\
         fn try_it(n: Int) -> Result<Int, Text> {{ Ok(Ok(n)?) }}\n\
         fn calls_length(n: Int) -> Int {{ let a = pure(n); a + length(n) }}\n\
         fn calls_caller(n: Int) -> Int {{ calls_length(n) }}\n\
         fn deep(n: Int) -> Int {{ {deep} }}\n\
         fn large(n: Int) -> Int {{ {large} }}\n\
         fn wide({params}) -> Int {{ p16 }}\n\
         fn pure(n: Int) -> Int {{ n * 2 }}\n\
         fn main() -> Unit uses {{io}} {{\n\
           io.print(record(P {{ x: 1 }})); io.print(makes_record(2)); io.print(literal(3)); io.print(payload(4)); io.print(option(5));\n\
           io.print(length(6)); io.print(event(Aa)); io.print(calls_length(7)); io.print(calls_caller(8)); io.print(deep(0)); io.print(large(0));\n\
           io.print(wide(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16)); io.print(pure(21))\n\
         }}\n"
    );
    // The checker recurses too, and a test thread's 2 MB is not enough for `deep` in a debug build.
    let big = std::thread::Builder::new().stack_size(64 << 20);
    let (seen, jit) = std::thread::scope(|s| big.spawn_scoped(s, || agree(&src)).unwrap().join().unwrap());
    assert_eq!(seen.output, ["1", "2", "3", "false", "5", "9", "true", "24", "27", "501", "1", "16", "42"]);
    let why: BTreeMap<&str, &str> = jit.report().iter().filter_map(|f| f.native.as_ref().err().map(|(_, why)| (f.name, *why))).collect();
    assert_eq!(why["record"], "parameter `p` has type `P`, which needs a heap");
    assert_eq!(why["makes_record"], "calls `record`, which is interpreted");
    assert_eq!(why["event"], "`is_ok` needs `Result`, which needs a heap");
    assert_eq!(why["try_it"], "returns `Result<Int, Text>`, which needs a heap");
    assert_eq!(why["calls_caller"], "calls `calls_length`, which is interpreted");
    assert_eq!(why["deep"], "an expression is nested too deeply");
    assert_eq!(why["large"], "the function is too large");
    assert_eq!(why["wide"], "has more than 16 parameters");
    assert_eq!(why.len(), jit.report().len() - 1, "only `pure` is native: {:?}", why);
    // main, calls_length (twice) reach `pure`.
    assert_eq!(jit.calls(), 3);
}

/// The bound on a function's size is there so that ten thousand of the largest frames fit on the interpreter's stack.
#[test]
fn the_largest_frames_fit_the_stack() {
    // The cheapest way to keep a value alive across the recursion: one node to make it and two to use it.
    let lets: String = (0..1300).map(|i| format!("let v{i} = one(); ")).collect();
    let sums: Vec<String> = (0..13).map(|s| format!("({})", (0..100).map(|i| format!("v{}", s * 100 + i)).collect::<Vec<_>>().join(" + "))).collect();
    let src = format!(
        "fn one() -> Int {{ 1 }}\n\
         fn wide(n: Int) -> Int {{ {lets}let r = if n == 0 {{ 0 }} else {{ wide(n - 1) }}; r + {} }}\n",
        sums.join(" + ")
    );
    let run = || {
        let items = parse(&src);
        let jit = Jit::compile(&src, &items).unwrap();
        let wide = jit.function("wide").expect("within the limits");
        (wide.call(&[9_999]), wide.call(&[10_000]).map_err(|d| d.message))
    };
    let big = std::thread::Builder::new().stack_size(1 << 30);
    let (deepest, too_deep) = std::thread::scope(|s| big.spawn_scoped(s, run).unwrap().join().unwrap());
    assert_eq!(deepest.unwrap(), 13_000_000);
    assert!(too_deep.unwrap_err().contains("too deep"));
}

#[test]
fn native_functions_can_be_called_directly() {
    let src = "type Side = Buy | Sell\n\
               fn fee(units: Int, side: Side) -> Int requires units > 0 { match side { Buy => units * 2, Sell => units } }\n\
               fn not(b: Bool) -> Bool { !b }\n\
               fn name(s: Side) -> Text { match s { Buy => \"buy\", Sell => \"sell\" } }\n";
    let items = parse(src);
    let jit = Jit::compile(src, &items).unwrap();
    let fee = jit.function("fee").unwrap();
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| (1..1000).for_each(|n| assert_eq!((fee.call(&[n, 0]).unwrap(), fee.call(&[n, 1]).unwrap()), (2 * n, n))));
        }
    });
    let failed = show(src, &fee.call(&[0, 1]).unwrap_err());
    assert!(failed.contains("E0403") && failed.contains("called here with units = 0, side = Sell"), "{}", failed);
    let not = jit.function("not").unwrap();
    assert_eq!((not.call(&[0]).unwrap(), not.call(&[1]).unwrap()), (1, 0));
    assert!(jit.function("name").is_none(), "interpreted");
    assert!(jit.function("nobody").is_none());
}

/// Code generation on many threads produces the same program as on one.
#[test]
fn parallel_codegen_agrees() {
    let mut src = String::from("fn f0(n: Int) -> Int { n }\n");
    for i in 1..600 {
        writeln!(src, "fn f{i}(n: Int) -> Int {{ if n > {i} {{ f{}(n - 1) + {i} }} else {{ n * {i} }} }}", i - 1).unwrap();
    }
    src.push_str("fn main() -> Int { f599(1000) }\n");
    let items = parse(&src);
    let want = Interp::new(&src, &items).run_main().unwrap();
    for threads in [1, 8] {
        let jit = Jit::compile_on(&src, &items, threads).unwrap();
        assert_eq!(jit.stats.threads, threads);
        let mut i = Interp::new(&src, &items);
        i.native = Some(&jit);
        assert_eq!(i.run_main().unwrap(), want);
        assert_eq!(jit.calls(), 1);
    }
}

// Random well-typed programs, seeded, so a failure reproduces from its number.

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
    fn pick<T: Clone>(&mut self, xs: &[T]) -> T {
        xs[self.below(xs.len())].clone()
    }
}

const TYPES: [&str; 5] = ["Int", "Bool", "Unit", "Dir", "Light"];
const DIRS: [&str; 4] = ["Left", "Right", "Dir.Up", "Down"];
const LIGHTS: [&str; 3] = ["Red", "Light.Green", "Amber"];
const INTS: [&str; 14] =
    ["0", "1", "2", "3", "7", "10", "-1", "-2", "-13", "100", "3037000500", "4611686018427387904", "9223372036854775807", "(-9223372036854775807 - 1)"];

#[derive(Clone)]
struct FnSig {
    name: String,
    params: Vec<&'static str>,
    ret: &'static str,
    /// The first parameter counts down to zero.
    recursive: bool,
}

struct Gen {
    rng: Rng,
    fns: Vec<FnSig>,
    /// Calls the current body may still make, to keep run time bounded.
    calls: usize,
}

type Env = Vec<(String, &'static str)>;

impl Gen {
    fn leaf(&mut self, ty: &'static str, env: &Env) -> String {
        // Innermost binding of each name only: shadowed ones are not reachable.
        let mut seen: Vec<&str> = vec![];
        let mut vars = vec![];
        for (n, t) in env.iter().rev() {
            if !seen.contains(&n.as_str()) {
                seen.push(n);
                if *t == ty {
                    vars.push(n.clone());
                }
            }
        }
        if !vars.is_empty() && self.rng.chance(70) {
            return self.rng.pick(&vars);
        }
        match ty {
            "Int" => self.rng.pick(&INTS).to_string(),
            "Bool" => self.rng.pick(&["true", "false"]).to_string(),
            "Dir" => self.rng.pick(&DIRS).to_string(),
            "Light" => self.rng.pick(&LIGHTS).to_string(),
            _ => "()".to_string(),
        }
    }

    fn call(&mut self, f: &FnSig, env: &Env, depth: usize) -> String {
        let args: Vec<String> =
            f.params.iter().enumerate().map(|(i, t)| if i == 0 && f.recursive { self.rng.below(12).to_string() } else { self.expr(t, env, depth) }).collect();
        format!("{}({})", f.name, args.join(", "))
    }

    fn expr(&mut self, ty: &'static str, env: &Env, depth: usize) -> String {
        if depth == 0 || self.rng.chance(12) {
            return self.leaf(ty, env);
        }
        let d = depth - 1;
        match self.rng.below(12) {
            0 | 1 => format!("(if {} {{ {} }} else {{ {} }})", self.expr("Bool", env, d), self.expr(ty, env, d), self.expr(ty, env, d)),
            2 => {
                let (on, mut pats): (_, Vec<&str>) =
                    if self.rng.chance(50) { ("Dir", vec!["Left", "Right", "Up", "Down"]) } else { ("Light", vec!["Red", "Green", "Amber"]) };
                let n = pats.len();
                pats.swap(0, self.rng.below(n));
                if self.rng.chance(50) {
                    pats.truncate(1 + self.rng.below(n));
                    pats.push("_");
                }
                let arms: Vec<String> = pats.iter().map(|p| format!("{} => {}", p, self.expr(ty, env, d))).collect();
                format!("(match {} {{ {} }})", self.scrutinee(on, env, d), arms.join(", "))
            }
            3 | 4 => {
                let mut env = env.clone();
                let mut out = String::from("{ ");
                for _ in 0..1 + self.rng.below(3) {
                    if self.rng.chance(15) {
                        write!(out, "{}; ", self.expr("Unit", &env, d)).unwrap();
                        continue;
                    }
                    let t = self.rng.pick(&TYPES);
                    let name = self.rng.pick(&["a", "b", "c", "x", "y"]);
                    let v = self.expr(t, &env, d);
                    let ann = if v.contains("todo()") || self.rng.chance(30) { format!(": {}", t) } else { String::new() };
                    write!(out, "let {}{} = {}; ", name, ann, v).unwrap();
                    env.push((name.to_string(), t));
                }
                write!(out, "{} }}", self.expr(ty, &env, d)).unwrap();
                out
            }
            5 | 6 if self.calls > 0 => {
                let fits: Vec<FnSig> = self.fns.iter().filter(|f| f.ret == ty).cloned().collect();
                if fits.is_empty() {
                    return self.leaf(ty, env);
                }
                self.calls -= 1;
                let f = self.rng.pick(&fits);
                self.call(&f, env, d)
            }
            7 if self.rng.chance(6) => "todo()".to_string(),
            _ => match ty {
                "Int" if self.rng.chance(12) => format!("-({})", self.expr("Int", env, d)),
                "Int" => {
                    let op = self.rng.pick(&["+", "-", "*", "/", "+", "-"]);
                    format!("({} {} {})", self.expr("Int", env, d), op, self.expr("Int", env, d))
                }
                "Bool" => match self.rng.below(6) {
                    0 => format!("!{}", self.expr("Bool", env, d)),
                    1 | 2 => format!("({} {} {})", self.expr("Bool", env, d), self.rng.pick(&["&&", "||"]), self.expr("Bool", env, d)),
                    3 => {
                        let t = self.rng.pick(&TYPES);
                        format!("({} {} {})", self.expr(t, env, d), self.rng.pick(&["==", "!="]), self.expr(t, env, d))
                    }
                    _ => format!("({} {} {})", self.expr("Int", env, d), self.rng.pick(&["<", "<=", ">", ">="]), self.expr("Int", env, d)),
                },
                // Mostly true, or no program would get far.
                "Unit" => format!("assert({} || {})", self.expr("Bool", env, d), self.rng.pick(&["true", "true", "true", "false"])),
                _ => self.leaf(ty, env),
            },
        }
    }

    /// The checker rejects matching on a value that is never produced, so one that may not be gets a type.
    fn scrutinee(&mut self, ty: &'static str, env: &Env, depth: usize) -> String {
        let e = self.expr(ty, env, depth);
        if e.contains("todo()") {
            format!("{{ let s: {} = {}; s }}", ty, e)
        } else {
            e
        }
    }

    /// A body for `f` that makes exactly one self call, in a random position, until its first argument reaches zero.
    fn recursive_body(&mut self, f: &FnSig, env: &Env) -> String {
        let again = |g: &mut Gen, env: &Env| {
            let rest: Vec<String> = f.params[1..].iter().map(|t| g.expr(t, env, 1)).collect();
            format!("{}({})", f.name, [vec!["n - 1".to_string()], rest].concat().join(", "))
        };
        let step = match self.rng.below(5) {
            0 => again(self, env),
            1 => {
                let t = self.rng.pick(&TYPES);
                let bound = [env.clone(), vec![("x".to_string(), t)]].concat();
                format!("let x: {} = {}; {}", t, self.expr(t, env, 2), again(self, &bound))
            }
            2 => format!("if {} {{ {} }} else {{ {} }}", self.expr("Bool", env, 2), again(self, env), self.expr(f.ret, env, 2)),
            3 => format!("match {} {{ Left => {}, _ => {} }}", self.scrutinee("Dir", env, 1), self.expr(f.ret, env, 1), again(self, env)),
            _ => {
                let bound = [env.clone(), vec![("r".to_string(), f.ret)]].concat();
                format!("let r = {}; {}", again(self, env), self.expr(f.ret, &bound, 2))
            }
        };
        format!("if n <= 0 {{ {} }} else {{ {} }}", self.expr(f.ret, env, 2), step)
    }

    fn program(&mut self) -> String {
        let mut src = String::from(
            "type Dir = Left | Right | Up | Down\n\
             machine Light { states Red, Green, Amber initial Red final Amber on go: Red -> Green on slow: Green -> Amber }\n",
        );
        for i in 0..3 + self.rng.below(5) {
            let recursive = self.rng.chance(40);
            let mut params: Vec<&str> = (0..self.rng.below(5)).map(|_| self.rng.pick(&TYPES)).collect();
            if recursive {
                params.insert(0, "Int");
            }
            let f = FnSig { name: format!("f{}", i), params, ret: self.rng.pick(&TYPES), recursive };
            let names = ["n", "a", "b", "c", "x"];
            let offset = usize::from(!recursive);
            let env: Env = f.params.iter().enumerate().map(|(i, t)| (names[i + offset].to_string(), *t)).collect();
            let shown: Vec<String> = env.iter().map(|(n, t)| format!("{}: {}", n, t)).collect();
            write!(src, "fn {}({}) -> {}", f.name, shown.join(", "), f.ret).unwrap();
            self.calls = 1;
            if self.rng.chance(25) {
                write!(src, " requires {} || {}", self.expr("Bool", &env, 2), self.rng.pick(&["true", "false"])).unwrap();
            }
            if self.rng.chance(25) {
                let bound = [env.clone(), vec![("result".to_string(), f.ret)]].concat();
                write!(src, " ensures {} || {}", self.expr("Bool", &bound, 2), self.rng.pick(&["true", "false"])).unwrap();
            }
            self.calls = 2;
            let body = if recursive { self.recursive_body(&f, &env) } else { self.expr(f.ret, &env, 4) };
            writeln!(src, " {{ {} }}", body).unwrap();
            self.fns.push(f);
        }
        // Tests report values through a failing contract, so a wrong value cannot hide behind a passing assert.
        for t in TYPES {
            writeln!(src, "fn shown_{}(got: {t}) -> Unit requires false {{ () }}", t.to_lowercase()).unwrap();
        }
        let fns = self.fns.clone();
        for (i, f) in fns.iter().enumerate() {
            for k in 0..4 {
                // The first two functions cannot call other recursive ones often, so a deep run stays cheap.
                let call = if f.recursive && k == 0 && i < 2 {
                    let near_limit = (9_996 + self.rng.below(8)).to_string();
                    let rest: Vec<String> = f.params[1..].iter().map(|t| self.leaf(t, &vec![])).collect();
                    format!("{}({})", f.name, [vec![near_limit], rest].concat().join(", "))
                } else {
                    self.call(f, &vec![], 1)
                };
                writeln!(src, "test \"{} {}\" {{ shown_{}({}) }}", i, k, f.ret.to_lowercase(), call).unwrap();
            }
        }
        src.push_str("fn main() -> Unit uses {io} {\n");
        for f in &fns {
            let call = self.call(f, &vec![], 1);
            writeln!(src, "  io.print({});", call).unwrap();
        }
        src.push_str("  ()\n}\n");
        src
    }
}

#[test]
fn random_programs() {
    let range = std::env::var("TATO_FUZZ").unwrap_or("100".into());
    let (from, to) = range.split_once("..").unwrap_or(("0", &range));
    let (from, to): (u64, u64) = (from.parse().unwrap(), to.parse().unwrap());
    let n = to - from;
    let mut hits: BTreeMap<&str, usize> = BTreeMap::new();
    let mut native_calls = 0;
    for seed in from..to {
        let src = Gen { rng: Rng(seed), fns: vec![], calls: 0 }.program();
        let (seen, jit) = agree(&format!("/// seed {}\n{}", seed, src));
        for f in jit.report() {
            assert!(f.native.is_ok() || f.name == "main", "`{}` is not native in seed {}: {:?}\n{}", f.name, seed, f.native, src);
        }
        native_calls += jit.calls();
        for (_, r) in &seen.tests {
            let e = r.as_ref().unwrap_err();
            for what in ["`requires false`", "integer overflow", "division by zero", "too deep", "todo()", "E0403", "E0404", "E0405"] {
                if e.contains(what) && (what != "E0403" || !e.contains("`requires false`")) {
                    *hits.entry(what).or_default() += 1;
                }
            }
        }
    }
    println!("{} programs, {} native calls, outcomes: {:?}", n, native_calls, hits);
    // A fuzzer that only ever fails one way proves little.
    for what in ["`requires false`", "integer overflow", "division by zero", "too deep", "todo()", "E0403", "E0404", "E0405"] {
        assert!(hits.get(what).copied().unwrap_or(0) as u64 >= n / 60, "`{}` is barely exercised: {:?}", what, hits);
    }
}
