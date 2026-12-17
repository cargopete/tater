//! In-process plugin call overhead compared with the host-process JSON-lines path.
//!
//!     cargo bench --bench plugin
//!
//! Both sides call `double(x)` with `x = 21` and encode/decode JSON. The host path keeps one child
//! process alive (the protocol from #86); it pays one pipe write, one pipe read and two flushes per call.

use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tato::check_source;
use tato::plugin::{ExternDecl, Plugin};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

#[cfg(target_os = "macos")]
const EXT: &str = "dylib";
#[cfg(not(target_os = "macos"))]
const EXT: &str = "so";

fn build(tag: &str, src: &str, args: &[&str]) -> PathBuf {
    let dir = PathBuf::from(ROOT).join("target").join("bench-plugins");
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join(format!("{}{}", tag, if args.contains(&"--crate-type=cdylib") { format!(".{}", EXT) } else { String::new() }));
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let mut cmd = Command::new(rustc);
    cmd.args(["--edition=2021", "-O"]).args(args).arg(Path::new(ROOT).join(src)).arg("-o").arg(&out);
    let o = cmd.output().expect("run rustc");
    assert!(o.status.success(), "rustc failed:\n{}", String::from_utf8_lossy(&o.stderr));
    out
}

fn decls() -> Vec<ExternDecl> {
    let src = "type Order = { id: Int, total: Int }\nfn make_order(id: Int, total: Int) -> Order { Order { id: id, total: total } }\nfn double(x: Int) -> Int { x * 2 }\nfn boom() -> Int { 0 }\n";
    let (items, diags) = check_source(src);
    assert!(diags.is_empty(), "{:?}", diags);
    items
        .unwrap()
        .iter()
        .filter_map(|it| match it {
            tato::ast::Item::Fn(f) => Some(ExternDecl::from_fn(f)),
            _ => None,
        })
        .collect()
}

fn median(n: usize, mut f: impl FnMut()) -> Duration {
    let mut v: Vec<Duration> = (0..n)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .collect();
    v.sort();
    v[n / 2]
}

fn main() {
    let plugin_path = build("libplugin", "tests/fixtures/plugin.rs", &["--crate-type=cdylib"]);
    let host_path = build("host", "tests/fixtures/host.rs", &[]);
    let plugin = Plugin::load(&plugin_path, &decls()).expect("load fixture plugin");
    let args = json!({"x": 21});

    for _ in 0..1000 {
        assert_eq!(plugin.call_raw("double", &args).unwrap(), json!(42));
    }
    let in_proc_calls = 200_000u64;
    let in_proc = median(5, || {
        for _ in 0..in_proc_calls {
            std::hint::black_box(plugin.call_raw("double", &args).unwrap());
        }
    });

    let mut child = Command::new(&host_path).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().expect("start host fixture");
    let mut to_host = child.stdin.take().unwrap();
    let mut from_host = BufReader::new(child.stdout.take().unwrap());
    let host_call = |to_host: &mut std::process::ChildStdin, from_host: &mut BufReader<std::process::ChildStdout>, id: u64| {
        writeln!(to_host, "{{\"id\":{},\"fn\":\"double\",\"args\":{{\"x\":21}}}}", id).unwrap();
        to_host.flush().unwrap();
        let mut line = String::new();
        from_host.read_line(&mut line).unwrap();
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["ok"], 42);
    };
    for id in 0..1000 {
        host_call(&mut to_host, &mut from_host, id);
    }
    let host_calls = 20_000u64;
    let host_proc = median(5, || {
        for id in 0..host_calls {
            host_call(&mut to_host, &mut from_host, id);
        }
    });
    drop(to_host);
    let _ = child.wait();

    let per = |d: Duration, n: u64| d.as_secs_f64() * 1e9 / n as f64;
    let (ip_ns, hp_ns) = (per(in_proc, in_proc_calls), per(host_proc, host_calls));
    println!("\n`double(21)` call overhead, median of 5 runs (ns/call)");
    println!("in-process plugin   {:>10.1} ns/call   {:>12.0} calls/s", ip_ns, 1e9 / ip_ns);
    println!("host process        {:>10.1} ns/call   {:>12.0} calls/s", hp_ns, 1e9 / hp_ns);
    println!("speed-up            {:>10.1}x", hp_ns / ip_ns);
}
