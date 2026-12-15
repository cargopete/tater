//! Shared by the benchmarks: they are plain programs that print what they measured and on what.

use std::process::Command;
use std::time::{Duration, Instant};

fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(cmd).args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// No number means anything without this line above it.
pub fn print_machine() {
    let cpu = output("sysctl", &["-n", "machdep.cpu.brand_string"])
        .or_else(|| std::fs::read_to_string("/proc/cpuinfo").ok()?.lines().find(|l| l.starts_with("model name"))?.split(": ").nth(1).map(String::from));
    let mem = output("sysctl", &["-n", "hw.memsize"]).and_then(|s| s.parse::<u64>().ok()).map(|b| format!(", {} GB", b >> 30)).unwrap_or_default();
    let cores = std::thread::available_parallelism().map_or(0, |n| n.get());
    let load = output("uptime", &[]).and_then(|s| s.rsplit(": ").next().map(String::from)).unwrap_or_default();
    println!("machine: {}, {} cores{}, {} {}", cpu.unwrap_or_else(|| "unknown CPU".into()), cores, mem, std::env::consts::OS, std::env::consts::ARCH);
    println!("load average before the run: {}", load);
}

pub fn time<T>(f: impl FnOnce() -> T) -> (Duration, T) {
    let t = Instant::now();
    let v = f();
    (t.elapsed(), v)
}
