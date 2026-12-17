//! Minimal JSON-lines host process for `benches/plugin.rs` (the host-process path from #86).
//! Reads `{"id":N,"fn":"double","args":{"x":K}}` and answers `{"id":N,"ok":2*K}`.

use std::io::{self, BufRead, Write};

fn number(line: &str, key: &str) -> Option<i64> {
    let pat = format!("\"{}\":", key);
    let start = line.find(&pat)? + pat.len();
    let rest = line[start..].trim_start();
    let end = rest.find(|c: char| !c.is_ascii_digit() && c != '-').unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let id = number(&line, "id").unwrap_or(1);
        let x = number(&line, "x").unwrap_or(0);
        let _ = writeln!(out, "{{\"id\":{},\"ok\":{}}}", id, x.saturating_mul(2));
        let _ = out.flush();
    }
}
