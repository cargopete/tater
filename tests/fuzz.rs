//! `tato fuzz`: inputs from types, the overflow in `price_total`, repeatable runs, shrinking, and the call it prints.

use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

/// Writes `src` to a file of its own, so tests do not share one.
fn temp(name: &str, src: &str) -> String {
    let dir = std::env::temp_dir().join(format!("tato-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, src).unwrap();
    path.to_string_lossy().into_owned()
}

const SHOP: &str = "examples/shop.tato";

#[test]
fn finds_the_overflow_in_price_total() {
    let (code, out, _) = tato(&["fuzz", SHOP]);
    assert_eq!(code, 1, "{}", out);
    assert!(out.contains("price_total") && out.contains("FAILED"), "{}", out);
    assert!(out.contains("E0406 integer overflow"), "{}", out);
    assert!(out.contains("price_total(Money { cents: "), "{}", out);
}

#[test]
fn the_same_seed_gives_the_same_run_and_the_repeat_command_works() {
    let (_, a, _) = tato(&["fuzz", SHOP, "--seed", "7"]);
    let (_, b, _) = tato(&["fuzz", SHOP, "--seed", "7"]);
    assert_eq!(a, b);
    let line = a.lines().find(|l| l.trim_start().starts_with("repeat: ")).expect("a repeat command");
    let cmd = line.trim_start().strip_prefix("repeat: tato ").unwrap();
    assert!(cmd.contains("--seed 7") && cmd.contains("--fn price_total"), "{}", cmd);
    let args: Vec<&str> = cmd.split(' ').collect();
    let (code, again, _) = tato(&args);
    assert_eq!(code, 1);
    // The same fn, drawn from the same stream: the same failure, not just some failure.
    let call = |s: &str| s.lines().find(|l| l.trim_start().starts_with("price_total(")).map(str::to_string);
    assert_eq!(call(&a), call(&again));
}

#[test]
fn a_failure_is_shrunk_and_printed_as_a_call_that_fails_as_a_test() {
    let (_, out, _) = tato(&["fuzz", SHOP, "--runs", "50"]);
    let call = out.lines().find(|l| l.trim_start().starts_with("price_total(")).expect("a call").trim().to_string();
    // Shrunk: the quantity is the smallest that overflows next to an Int this large, not the 64-bit noise it was found as.
    let found = out.lines().find(|l| l.contains("first found as")).map(|l| l.len()).unwrap_or(usize::MAX);
    assert!(call.len() <= found, "{}", out);
    // Pasted into a `test`, the call fails the same way.
    let shop = std::fs::read_to_string(root().join(SHOP)).unwrap();
    let path = temp("repro.tato", &format!("{}\ntest \"repro\" {{\n  {}\n}}\n", shop, call));
    let (code, out, _) = tato(&["test", &path]);
    assert_eq!(code, 1, "{}", out);
    assert!(out.contains("E0406") && out.contains("integer overflow"), "{}", out);
}

#[test]
fn a_clean_fn_passes_and_counts_its_inputs() {
    let path = temp("clean.tato", "fn dbl(n: Int) -> Int\n  requires n >= 0 && n < 1000\n  ensures result == n + n\n{ n + n }\n");
    let (code, out, _) = tato(&["fuzz", &path, "--runs", "30"]);
    assert_eq!(code, 0, "{}", out);
    assert!(out.contains("dbl") && out.contains("ok"), "{}", out);
    assert!(out.contains("met requires    30"), "{}", out);
}

#[test]
fn a_requires_that_turns_away_nearly_everything_is_barely_tested() {
    let path = temp("barely.tato", "fn same(n: Int) -> Int\n  requires n == 123456789\n  ensures result == n\n{ n }\n");
    let (code, out, _) = tato(&["fuzz", &path, "--runs", "30"]);
    assert_eq!(code, 0, "{}", out);
    assert!(out.contains("BARELY TESTED"), "{}", out);
    assert!(!out.contains(" ok "), "{}", out);
    let (_, json, _) = tato(&["fuzz", &path, "--runs", "30", "--json"]);
    assert!(json.contains("\"status\":\"BARELY TESTED\"") && json.contains("\"barely_tested\":1"), "{}", json);
}

#[test]
fn shrinks_a_list_and_a_sum_to_the_smallest_failing_call() {
    let src = "type Shape = Dot | Box(Int, Int)\n\
fn first(xs: List<Int>, s: Shape, flag: Bool) -> Int\n  ensures result >= 0\n{ match s { Dot => 0, Box(a, b) => if flag { 0 - 1 } else { a - b } } }\n";
    let path = temp("shrink.tato", src);
    let (code, out, _) = tato(&["fuzz", &path]);
    assert_eq!(code, 1, "{}", out);
    // No list items, `Box` over `Dot` (which cannot fail), and the flag that does not need the second branch.
    let call = out.lines().find(|l| l.starts_with("  first(")).expect("a call");
    assert!(call.starts_with("  first([], Box(") && call.ends_with(", false)"), "{}", out);
}

#[test]
fn fns_with_effects_are_left_alone() {
    let path = temp("effects.tato", "fn send(n: Int) -> Result<Unit, Text> uses {net}\n  ensures n < 0\n{ net.post(\"https://x.example\", n) }\n");
    let (code, out, _) = tato(&["fuzz", &path]);
    assert_eq!(code, 0, "{}", out);
    assert!(out.contains("0 fn(s)"), "{}", out);
    let (code, _, err) = tato(&["fuzz", &path, "--fn", "send"]);
    assert_eq!(code, 2, "{}", err);
}

#[test]
fn bad_usage_and_bad_programs() {
    assert_eq!(tato(&["fuzz"]).0, 2);
    assert_eq!(tato(&["fuzz", SHOP, "--seed", "x"]).0, 2);
    assert_eq!(tato(&["fuzz", SHOP, "--runs", "0"]).0, 2);
    assert_eq!(tato(&["fuzz", SHOP, "--nope"]).0, 2);
    assert_eq!(tato(&["fuzz", "no/such/file.tato"]).0, 2);
    let path = temp("broken.tato", "fn f(n: Int) -> Int { n +\n");
    assert_eq!(tato(&["fuzz", &path]).0, 1);
}

/// Every value the generator makes for a parameter of the example programs is one that the JSON boundary reads back, so
/// it is well typed: right fields, right variants, right states.
#[test]
fn generated_values_have_the_declared_types() {
    for file in ["examples/raft/raft.tato", "examples/nuthatch/indexer.tato", "examples/tools/orders.tato", SHOP] {
        let src = std::fs::read_to_string(root().join(file)).unwrap();
        let (items, diags) = tato::check_source(&src);
        assert!(diags.is_empty(), "{}", file);
        let items = items.unwrap();
        let gen = tato::fuzz::Gen::new(&items);
        let types = tato::schema::Types::new(&items);
        let mut rng = tato::fuzz::Rng::new(3);
        for it in &items {
            let tato::ast::Item::Fn(f) = it else { continue };
            for p in &f.params {
                for i in 0..40 {
                    let v = gen.value(&p.ty, &mut rng, 1 + i % 6, 2 + i % 4);
                    let json = tato::schema::encode(&v);
                    assert!(types.decode(&p.ty, &json, "$").is_ok(), "{} `{}: {}` made {} ({})", file, p.name, p.ty, v.debug(), json);
                }
            }
        }
    }
}
