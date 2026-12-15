//! spawn <task|thread> <batch|roundtrip|parked> <n> <reps>. Modes are described in ../spawn.py.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, mpsc};
use std::time::Instant;
use tokio::sync::Semaphore;

const WARMUP: usize = 3;

fn expect(total: usize, n: usize) {
    assert_eq!(total, n * n.saturating_sub(1) / 2, "lost work for n={n}");
}

async fn task_batch(n: usize) -> usize {
    let tasks: Vec<_> = (0..n).map(|i| tokio::spawn(async move { i })).collect();
    let mut total = 0;
    for task in tasks {
        total += task.await.unwrap();
    }
    total
}

async fn task_roundtrip(n: usize) -> usize {
    let mut total = 0;
    for i in 0..n {
        total += tokio::spawn(async move { i }).await.unwrap();
    }
    total
}

async fn task_parked(n: usize) {
    let gate = Arc::new(Semaphore::new(0));
    let started = Arc::new(AtomicUsize::new(0));
    for _ in 0..n {
        let (gate, started) = (gate.clone(), started.clone());
        tokio::spawn(async move {
            started.fetch_add(1, Ordering::Relaxed);
            let _ = gate.acquire().await;
        });
    }
    while started.load(Ordering::Relaxed) < n {
        tokio::task::yield_now().await;
    }
    finish_parked(n);
}

fn thread_batch(n: usize) -> usize {
    let threads: Vec<_> = (0..n).map(|i| std::thread::spawn(move || i)).collect();
    threads.into_iter().map(|t| t.join().unwrap()).sum()
}

fn thread_roundtrip(n: usize) -> usize {
    (0..n).map(|i| std::thread::spawn(move || i).join().unwrap()).sum()
}

fn thread_parked(n: usize) {
    let gate = Arc::new(Barrier::new(n + 1));
    let (ready, started) = mpsc::channel();
    for _ in 0..n {
        let (gate, ready) = (gate.clone(), ready.clone());
        std::thread::spawn(move || {
            ready.send(()).unwrap();
            gate.wait();
        });
    }
    started.iter().take(n).for_each(drop);
    finish_parked(n);
}

fn finish_parked(n: usize) -> ! {
    println!("{{\"live\": {n}}}");
    std::process::exit(0)
}

fn print(ns: &[f64]) {
    println!("{{\"ns\": {ns:?}}}");
}

async fn run_tasks(mode: String, n: usize, reps: usize) {
    if mode == "parked" {
        return task_parked(n).await;
    }
    let mut ns = vec![];
    for rep in 0..WARMUP + reps {
        let start = Instant::now();
        let total = if mode == "batch" { task_batch(n).await } else { task_roundtrip(n).await };
        let elapsed = start.elapsed().as_nanos() as f64;
        expect(total, n);
        if rep >= WARMUP {
            ns.push(elapsed / n as f64);
        }
    }
    print(&ns);
}

fn run_threads(mode: &str, n: usize, reps: usize) {
    if mode == "parked" {
        return thread_parked(n);
    }
    let mut ns = vec![];
    for rep in 0..WARMUP + reps {
        let start = Instant::now();
        let total = if mode == "batch" { thread_batch(n) } else { thread_roundtrip(n) };
        let elapsed = start.elapsed().as_nanos() as f64;
        expect(total, n);
        if rep >= WARMUP {
            ns.push(elapsed / n as f64);
        }
    }
    print(&ns);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (kind, mode, n, reps) = (&args[1], args[2].clone(), args[3].parse().unwrap(), args[4].parse().unwrap());
    if kind == "thread" {
        return run_threads(&mode, n, reps);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().build().unwrap();
    // Spawning from a worker takes tokio's fast path; spawning from `block_on` goes through the
    // shared injection queue and would make tokio look slower than it is.
    runtime.block_on(async { tokio::spawn(run_tasks(mode, n, reps)).await.unwrap() });
}
