use std::time::{Duration, Instant};
use tato::interp::{Interp, Value};
use tato::{check_source, diag::Diag};

const LISTS: &str = include_str!("../benches/programs/lists.tato");

fn run(src: &str) -> Result<Value, Diag> {
    let (items, diags) = check_source(src);
    assert!(diags.is_empty(), "{diags:?}");
    Interp::new(src, &items.unwrap()).run_main()
}

#[test]
fn million_element_list() {
    assert_eq!(run(LISTS).unwrap(), Value::Int(500000500000));
}

#[test]
fn list_scaling() {
    let (items, diags) = check_source(LISTS);
    assert!(diags.is_empty(), "{diags:?}");
    let items = items.unwrap();
    let mut interp = Interp::new(LISTS, &items);
    let mut small = Vec::new();
    let mut large = Vec::new();
    for _ in 0..5 {
        for (n, times) in [(20_000_i64, &mut small), (200_000, &mut large)] {
            let start = Instant::now();
            assert_eq!(interp.call_named("lists", vec![Value::Int(n)]).unwrap(), Value::Int(n * (n + 1) / 2));
            times.push(start.elapsed());
        }
    }
    fn median(times: &mut [Duration]) -> Duration {
        times.sort();
        times[2]
    }
    let (small, large) = (median(&mut small), median(&mut large));
    assert!(large < small * 15, "20,000: {small:?}; 200,000: {large:?}");
}

#[test]
fn non_tail_recursion_keeps_depth_diagnostic() {
    let d = run("fn count(n: Int) -> Int { if n == 0 { 0 } else { 1 + count(n - 1) } } fn main() -> Int { count(20000) }").unwrap_err();
    assert_eq!(d.code, "E0406");
    assert_eq!(d.message, "recursion is too deep (more than 10000 calls)");
}

#[test]
fn mutual_tail_calls() {
    assert_eq!(run("fn even(n: Int) -> Bool { if n == 0 { true } else { odd(n - 1) } } fn odd(n: Int) -> Bool { if n == 0 { false } else { even(n - 1) } } fn main() -> Bool { even(1000000) }").unwrap(), Value::Bool(true));
}

#[test]
fn tail_calls_preserve_contracts_and_aliases() {
    let src = "fn next(n: Int) -> Int requires n > 0 { n }
fn outer(n: Int) -> Int ensures result == n { next(n) }
fn main() -> Int { outer(0) }";
    assert_eq!(run(src).unwrap_err().code, "E0403");
    let src = "fn next(n: Int) -> Int { n + 1 }
fn outer(n: Int) -> Int ensures result == n { next(n) }
fn main() -> Int { outer(1) }";
    assert_eq!(run(src).unwrap_err().code, "E0404");
    assert_eq!(run("fn main() -> Int { let a = [1]; let b = list.push(a, 2); list.len(a) * 10 + list.len(b) }").unwrap(), Value::Int(12));
}

#[test]
fn pending_postconditions_still_count_toward_depth() {
    let d = run("fn count(n: Int) -> Int ensures result >= 0 { if n == 0 { 0 } else { count(n - 1) } } fn main() -> Int { count(20000) }").unwrap_err();
    assert_eq!(d.code, "E0406");
    assert_eq!(d.message, "recursion is too deep (more than 10000 calls)");
}
