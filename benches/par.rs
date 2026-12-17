//! `list.par_map` over 10M `Int`s: speed-up by core count, and scalar against vector.
//!
//!     cargo bench --features jit --bench par
//!
//! Three bodies: the same arithmetic as a vector kernel, as scalar native code (an `if` keeps it from being a kernel), and
//! on the interpreter. Each at 1, 2, 4, ... cores, up to what the machine has. Best of three; a list of `Int` goes in and
//! out through `Value`, which is part of what is timed.

use std::time::Instant;
use tato::interp::{par_cores, Interp, Native, Value};
use tato::jit::Jit;

const N: usize = 10_000_000;

fn main() {
    let src = "
fn kernel(x: Int) -> Int { x * 3 + 7 - x }
fn scalar(x: Int) -> Int { if x >= 0 { x * 3 + 7 - x } else { x * 3 + 7 - x } }
fn run_kernel(xs: List<Int>) -> List<Int> { list.par_map(kernel, xs) }
fn run_scalar(xs: List<Int>) -> List<Int> { list.par_map(scalar, xs) }
";
    let (items, d) = tato::check_source(src);
    assert!(d.is_empty());
    let items = items.unwrap();
    let jit = Jit::compile(src, &items).unwrap();
    assert!(jit.is_kernel("kernel") && !jit.is_kernel("scalar"));
    let xs = Value::List((0..N as i64).map(Value::Int).collect());
    let max = par_cores();
    let mut cores = vec![];
    let mut c = 1;
    while c < max {
        cores.push(c);
        c *= 2;
    }
    cores.push(max);
    println!("{} Ints; {} cores available", N, max);
    println!("{:<28} {:>6} {:>10}", "body", "cores", "ms");
    for (label, run, native) in [
        ("vector kernel (jit)", "run_kernel", Some(&jit as &dyn Native)),
        ("scalar native code (jit)", "run_scalar", Some(&jit as &dyn Native)),
        ("interpreter", "run_scalar", None),
    ] {
        for c in &cores {
            std::env::set_var("TATO_THREADS", c.to_string());
            let best = (0..3)
                .map(|_| {
                    let mut i = Interp::new(src, &items);
                    i.native = native;
                    let t = Instant::now();
                    let out = i.call_named(run, vec![xs.clone()]).unwrap();
                    let t = t.elapsed();
                    assert!(matches!(&out, Value::List(v) if v.len() == N));
                    t
                })
                .min()
                .unwrap();
            println!("{:<28} {:>6} {:>10.1}", label, c, best.as_secs_f64() * 1e3);
        }
    }
}
