//! What the JIT buys at run time and costs at compile time.
//!
//!     cargo bench --bench jit --features jit
//!
//! `LINES=500000` changes the size of the generated corpus.

mod common;

use common::{print_machine, time};
use std::fmt::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use tato::ast::Item;
use tato::check_source;
use tato::interp::{Interp, Native, Value};
use tato::jit::Jit;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

const PROGRAMS: [&str; 4] = ["benches/programs/fib.tato", "benches/programs/primes.tato", "benches/programs/contracts.tato", "benches/programs/machine.tato"];

const EXAMPLES: [&str; 2] = ["examples/nuthatch/indexer.tato", "examples/raft/raft.tato"];

/// A program's name and source.
fn load(path: &str) -> (&str, String) {
    let name = path.rsplit('/').next().unwrap().trim_end_matches(".tato");
    (name, std::fs::read_to_string(Path::new(ROOT).join(path)).unwrap())
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// Median of `n` runs.
fn median(n: usize, mut f: impl FnMut()) -> Duration {
    let mut v: Vec<Duration> = (0..n).map(|_| time(&mut f).0).collect();
    v.sort();
    v[n / 2]
}

fn parse(src: &str) -> Vec<Item> {
    let (items, diags) = check_source(src);
    assert!(diags.is_empty(), "{:?}", diags);
    items.unwrap()
}

fn run(src: &str, items: &[Item], native: Option<&dyn Native>) -> (Value, Vec<String>) {
    let mut i = Interp::new(src, items);
    i.native = native;
    let v = i.run_main().unwrap();
    (v, i.output)
}

fn run_time() {
    println!("\nrun time of `main`, contracts on, median of 9 (native: of 99)");
    println!("program             interpreter       native  speed-up   functions native");
    for path in PROGRAMS.iter().chain(&EXAMPLES) {
        let (name, src) = load(path);
        let items = parse(&src);
        let jit = Jit::compile(&src, &items).unwrap();
        assert_eq!(run(&src, &items, None), run(&src, &items, Some(&jit)), "{}", name);
        let slow = median(9, || drop(run(&src, &items, None)));
        let fast = median(99, || drop(run(&src, &items, Some(&jit))));
        let report = jit.report();
        let native = report.iter().filter(|f| f.native.is_ok()).count();
        println!("{:<18} {:>9.3} ms {:>9.3} ms {:>8.1}x   {} of {}", name, ms(slow), ms(fast), slow.as_secs_f64() / fast.as_secs_f64(), native, report.len());
    }
}

/// What someone at a prompt waits for: the process has to start, and to check and compile the program, as well.
fn whole_command() {
    println!("\nthe whole command, median of 31");
    println!("program                tato run   with --jit  speed-up");
    let tato = |args: &[&str]| {
        let status = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(ROOT).stdout(Stdio::null()).status().unwrap();
        assert!(status.success(), "{:?}", args);
    };
    for path in PROGRAMS.iter().chain(&EXAMPLES) {
        let slow = median(31, || tato(&["run", path]));
        let fast = median(31, || tato(&["run", path, "--jit"]));
        println!("{:<18} {:>9.2} ms {:>9.2} ms {:>8.1}x", load(path).0, ms(slow), ms(fast), slow.as_secs_f64() / fast.as_secs_f64());
    }
}

/// Costs per call, without the thread the interpreter starts for each run.
fn call_costs() {
    let src = "fn fib(n: Int) -> Int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }\n\
               fn inc(n: Int) -> Int { n + 1 }\n";
    let items = parse(src);
    let jit = Jit::compile(src, &items).unwrap();
    let fib = jit.function("fib").unwrap();
    // fib(n) makes 2 * fib(n + 1) - 1 calls.
    let calls = 2 * fib.call(&[33]).unwrap() - 1;
    let d = median(9, || drop(std::hint::black_box(fib.call(&[32]))));
    println!("\nnative to native call, in fib(32): {:.2} ns over {} calls", d.as_secs_f64() * 1e9 / calls as f64, calls);

    let inc = jit.function("inc").unwrap();
    let n = 1_000_000;
    let d = median(9, || {
        let mut x = 0;
        for _ in 0..n {
            x = inc.call(&[x]).unwrap();
        }
        assert_eq!(x, n);
    });
    println!("Rust to native and back: {:.1} ns", d.as_secs_f64() * 1e9 / n as f64);
}

/// Functions of the kind the JIT accepts: arithmetic, branches, a match, a contract, a call to an earlier function.
fn corpus(lines: usize) -> String {
    let mut s = String::from("type Side = Buy | Sell | Hold\n\n");
    let per_fn = 14;
    for i in 0..lines / per_fn {
        let fee = if i == 0 { "units / 50".to_string() } else { format!("price_{}(units - 1, {}, Hold)", i - 1, i % 97) };
        write!(
            s,
            "/// Price of an order, with the fee for its side.\n\
             fn price_{i}(units: Int, cents: Int, side: Side) -> Int\n\
             \x20 requires units > {}\n\
             {{\n\
             \x20 let gross = units * cents + {};\n\
             \x20 let fee = if gross > {} && units < 1000 {{ {fee} }} else {{ 25 }};\n\
             \x20 match side {{\n\
             \x20   Buy => gross + fee,\n\
             \x20   Sell => gross - fee,\n\
             \x20   Hold => if fee >= gross {{ 0 }} else {{ gross / {} }}\n\
             \x20 }}\n\
             }}\n\n\n",
            i % 7,
            i % 31,
            1000 + i % 500,
            2 + i % 9
        )
        .unwrap();
    }
    s
}

fn compile_time() {
    let lines = std::env::var("LINES").ok().and_then(|s| s.parse().ok()).unwrap_or(100_000);
    let src = corpus(lines);
    let n = src.lines().count();
    let items = parse(&src);
    println!("\ncompile time: {} lines, {} functions, {:.1} bytes per line, median of 9", n, items.len() - 1, src.len() as f64 / n as f64);
    let rate = |d: Duration| n as f64 / d.as_secs_f64() / 1e6;
    let row = |phase: &str, d: Duration| println!("  {:<34} {:>9.1} ms {:>7.2}M lines/s", phase, ms(d), rate(d));

    let front = median(9, || drop(check_source(&src)));
    row("parse and check", front);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    for threads in [1, cores] {
        let mut runs: Vec<_> = (0..9).map(|_| time(|| Jit::compile_on(&src, &items, threads).unwrap())).map(|(d, jit)| (d, jit.stats)).collect();
        runs.sort_by_key(|(d, _)| *d);
        let (total, stats) = runs[4];
        row("lower to IR", stats.lower);
        row(&format!("generate code, {} thread(s)", stats.threads), stats.codegen);
        row("link", stats.link);
        row(&format!("source to native, {} thread(s)", stats.threads), front + total);
        if threads == cores {
            println!("  {:.1} MB of machine code, {} bytes per line", stats.code_bytes as f64 / 1e6, stats.code_bytes / n);
        }
    }
}

/// What a small program waits for before it runs.
fn start_up() {
    println!("\ncompiling a program that fits on a screen, median of 99");
    for path in PROGRAMS {
        let (name, src) = load(path);
        let items = parse(&src);
        let d = median(99, || drop(Jit::compile(&src, &items).unwrap()));
        println!("  {:<12} {:>6.2} ms for {} function(s)", name, ms(d), items.iter().filter(|i| matches!(i, Item::Fn(_))).count());
    }
}

fn main() {
    print_machine();
    run_time();
    whole_command();
    call_costs();
    start_up();
    compile_time();
}
