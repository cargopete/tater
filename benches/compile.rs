//! Single-threaded, warm, in-process compilation throughput.
mod common;
mod compile_support;

use std::{collections::BTreeMap, hint::black_box, time::Duration};

fn measure(mut f: impl FnMut()) -> f64 {
    common::time(&mut f);
    let mut samples = Vec::new();
    for _ in 0..7 {
        let start = std::time::Instant::now();
        let mut iterations = 0;
        while start.elapsed() < Duration::from_millis(100) {
            f();
            iterations += 1;
        }
        samples.push(start.elapsed().as_secs_f64() / iterations as f64);
    }
    samples.sort_by(f64::total_cmp);
    samples[3]
}

fn main() {
    if cfg!(debug_assertions) {
        panic!("use cargo bench for a release build");
    }
    common::print_machine();
    let output = std::env::var("COMPILE_RESULT").expect("set COMPILE_RESULT to the output JSON path");
    let mut results = BTreeMap::new();
    for (name, src) in [
        ("raft", include_str!("../examples/raft/raft.tato").to_owned()),
        ("indexer", include_str!("../examples/nuthatch/indexer.tato").to_owned()),
        ("generated-100k", compile_support::corpus()),
    ] {
        let (items, diagnostics) = tato::check_source(&src);
        assert!(diagnostics.is_empty(), "{name}: {diagnostics:?}");
        let items = items.unwrap();
        let mut phases = vec![
            (
                "parse",
                measure(|| {
                    black_box(tato::parser::parse(black_box(&src)).unwrap());
                }),
            ),
            (
                "check",
                measure(|| {
                    assert!(black_box(tato::check::check(&src, black_box(&items))).is_empty());
                }),
            ),
            (
                "parse+check",
                measure(|| {
                    let (_, d) = black_box(tato::check_source(black_box(&src)));
                    assert!(d.is_empty());
                }),
            ),
        ];
        #[cfg(feature = "jit")]
        {
            phases.push((
                "codegen",
                measure(|| {
                    black_box(tato::jit::Jit::compile(&src, black_box(&items)).unwrap());
                }),
            ));
            phases.push((
                "parse+check+codegen",
                measure(|| {
                    let (items, d) = tato::check_source(black_box(&src));
                    assert!(d.is_empty());
                    black_box(tato::jit::Jit::compile(&src, &items.unwrap()).unwrap());
                }),
            ));
        }
        for (phase, seconds) in phases.drain(..) {
            let rate = src.lines().count() as f64 / seconds;
            println!("{name} {phase}: {rate:.0} lines/s");
            results.insert(format!("{name}/{phase}"), rate);
        }
    }
    std::fs::write(output, serde_json::to_string_pretty(&results).unwrap()).unwrap();
    if let Ok(path) = std::env::var("COMPILE_BASELINE") {
        let baseline: BTreeMap<String, f64> = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(results.keys().collect::<Vec<_>>(), baseline.keys().collect::<Vec<_>>(), "baseline workloads differ");
        let mut failed = false;
        for (name, rate) in results {
            if compile_support::regression(rate, baseline[&name]) {
                eprintln!("{name}: regression: {rate:.0} versus {:.0} lines/s", baseline[&name]);
                failed = true;
            }
        }
        assert!(!failed, "compile throughput regressed by more than 10%");
    }
}
