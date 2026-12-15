//! Shared by the demos: arguments, terminal output, and running the real `tato` binary.
#![allow(dead_code)]

pub mod sabotage;
pub mod tot;

use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const RED: &str = "\x1b[38;2;226;88;62m";
pub const GOLD: &str = "\x1b[38;2;233;178;60m";
pub const GREEN: &str = "\x1b[38;2;146;184;92m";
pub const BLUE: &str = "\x1b[38;2;108;166;190m";
pub const GREY: &str = "\x1b[38;2;132;126;116m";
pub const BOLD: &str = "\x1b[1m";
const RESET: &str = "\x1b[0m";

pub struct Args {
    /// No pauses and no animation.
    pub fast: bool,
    /// Call a model instead of replaying the recording.
    pub live: bool,
    /// Where `--live` writes a new recording.
    pub save: Option<PathBuf>,
    pub rest: Vec<String>,
}

impl Args {
    pub fn parse() -> Args {
        let mut a = Args { fast: false, live: false, save: None, rest: vec![] };
        let mut it = std::env::args().skip(1);
        while let Some(x) = it.next() {
            match x.as_str() {
                "--fast" => a.fast = true,
                "--live" => a.live = true,
                "--save" => a.save = Some(it.next().unwrap_or_else(|| die("--save needs a file name")).into()),
                _ => a.rest.push(x),
            }
        }
        a
    }
    pub fn has(&self, flag: &str) -> bool {
        self.rest.iter().any(|x| x == flag)
    }
    pub fn value(&self, flag: &str) -> Option<&str> {
        let i = self.rest.iter().position(|x| x == flag)?;
        self.rest.get(i + 1).map(|s| s.as_str())
    }
    pub fn number(&self, flag: &str, default: u64) -> u64 {
        match self.value(flag) {
            Some(v) => v.parse().unwrap_or_else(|_| die(&format!("{} needs a number, got `{}`", flag, v))),
            None => default,
        }
    }
}

pub fn die(msg: &str) -> ! {
    eprintln!("{}", msg);
    std::process::exit(2)
}

/// In-place redraws are for terminals only; pipes and tests get plain lines.
pub fn is_tty() -> bool {
    std::io::stdout().is_terminal()
}

/// Whether a picture this big can be redrawn in place: one that wraps or scrolls leaves a mess. Says so if it cannot.
pub fn fits(cols: usize, rows: usize) -> bool {
    if !is_tty() {
        return false;
    }
    let o = Command::new("stty").arg("size").stdin(Stdio::inherit()).output();
    let size = o.ok().and_then(|o| {
        let s = String::from_utf8(o.stdout).ok()?;
        let (r, c) = s.trim().split_once(' ')?;
        Some((c.parse::<usize>().ok()?, r.parse::<usize>().ok()?))
    });
    let ok = size.is_none_or(|(c, r)| c >= cols && r >= rows);
    if !ok {
        println!("{}", paint(GREY, &format!("in a terminal of at least {} columns and {} rows there is more to see", cols, rows)));
    }
    ok
}

pub fn paint(style: &str, s: &str) -> String {
    if is_tty() && std::env::var_os("NO_COLOR").is_none() {
        format!("{}{}{}", style, s, RESET)
    } else {
        s.to_string()
    }
}

pub fn pause(fast: bool, ms: u64) {
    std::io::stdout().flush().ok();
    if !fast {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// The first line of `s`, cut to `n` characters.
pub fn clip(s: &str, n: usize) -> String {
    let line = s.lines().next().unwrap_or("");
    if line.chars().count() <= n {
        line.to_string()
    } else {
        line.chars().take(n.saturating_sub(1)).chain(['…']).collect()
    }
}

/// `s` broken at spaces into lines of at most `n` characters.
pub fn wrap(s: &str, n: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    for w in s.split(' ') {
        let last = out.last_mut().unwrap();
        if last.is_empty() {
            last.push_str(w);
        } else if last.chars().count() + 1 + w.chars().count() <= n {
            last.push(' ');
            last.push_str(w);
        } else {
            out.push(w.to_string());
        }
    }
    out
}

pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub fn read(rel: &str) -> String {
    let p = root().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| die(&format!("cannot read {}: {}", p.display(), e)))
}

/// A fresh directory for this run, removed when dropped.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("tato-{}-{}", name, std::process::id()));
        std::fs::create_dir_all(&d).unwrap_or_else(|e| die(&format!("cannot create {}: {}", d.display(), e)));
        Scratch(d)
    }
    pub fn write(&self, name: &str, text: &str) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, text).unwrap_or_else(|e| die(&format!("cannot write {}: {}", p.display(), e)));
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Out {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
    pub took: Duration,
    pub timed_out: bool,
}

/// `target/<profile>/tato`, next to the `examples` directory this demo was built into.
fn tato_bin() -> PathBuf {
    if let Some(p) = std::env::var_os("TATO_BIN") {
        return p.into();
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let bin = exe.parent().and_then(Path::parent).map(|d| d.join("tato")).unwrap_or_default();
    if !bin.exists() {
        die("no `tato` binary next to this demo; start it with its run.sh, or set TATO_BIN");
    }
    bin
}

/// Starts `tato` once. macOS scans a freshly built binary on first launch, which would land in the first timing.
pub fn warm_up() {
    tato(&["explain", "E0101"], Duration::from_secs(30));
}

/// Runs the real `tato` binary and times it, process start included.
pub fn tato(args: &[&str], limit: Duration) -> Out {
    let start = Instant::now();
    let mut child =
        Command::new(tato_bin()).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap_or_else(|e| die(&format!("cannot start tato: {}", e)));
    let slurp = |mut r: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut s = String::new();
            r.read_to_string(&mut s).ok();
            s
        })
    };
    let out = slurp(Box::new(child.stdout.take().unwrap()));
    let err = slurp(Box::new(child.stderr.take().unwrap()));
    let mut timed_out = false;
    let status = loop {
        match child.try_wait().expect("wait for tato") {
            Some(s) => break Some(s),
            None if start.elapsed() > limit => {
                child.kill().ok();
                child.wait().ok();
                timed_out = true;
                break None;
            }
            None => std::thread::sleep(Duration::from_micros(500)),
        }
    };
    let took = start.elapsed();
    Out { ok: status.is_some_and(|s| s.success()), stdout: out.join().unwrap(), stderr: err.join().unwrap(), took, timed_out }
}

/// `error[E0301] ...` blocks of human-readable tato output, one string per diagnostic.
pub fn blocks(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut open = false;
    for l in text.lines() {
        if l.starts_with("error[") {
            out.push(l.to_string());
            open = true;
        } else if l.trim().is_empty() {
            open = false;
        } else if open {
            let last = out.last_mut().unwrap();
            last.push('\n');
            last.push_str(l);
        }
    }
    out
}

/// (code, message, line) of one block from `blocks`.
pub fn headline(block: &str) -> (String, String, usize) {
    let first = block.lines().next().unwrap_or("");
    let code = first.split(['[', ']']).nth(1).unwrap_or("").to_string();
    let msg = first.split_once(": ").map(|x| x.1).unwrap_or(first).to_string();
    let line = block.lines().nth(1).and_then(|l| l.rsplit(':').nth(1)).and_then(|n| n.parse().ok()).unwrap_or(0);
    (code, msg, line)
}
