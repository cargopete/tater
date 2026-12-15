//! sabotage: break the Raft core every way a small set of edits can, and see what notices.

#[path = "../common/mod.rs"]
mod common;

use common::sabotage::{mutants, Mutant};
use common::*;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const FILE: &str = "examples/raft/raft.tato";
const GLOB: &str = "raft_*";
const COLS: usize = 52;

#[derive(Clone, Copy, PartialEq)]
enum Caught {
    Compiler,
    Contract,
    Test,
    Hung,
    /// Nothing complained, but `tato run` printed a different trace.
    TraceChanged,
    /// Nothing complained and nothing changed.
    Silent,
}

use Caught::*;

impl Caught {
    fn escaped(self) -> bool {
        matches!(self, TraceChanged | Silent)
    }
    fn style(self) -> &'static str {
        match self {
            Compiler => BLUE,
            Contract => GREEN,
            Test => GOLD,
            Hung => GREY,
            TraceChanged | Silent => RED,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Compiler => "compiler",
            Contract => "contract",
            Test => "test",
            Hung => "hung",
            TraceChanged => "escaped, trace changed",
            Silent => "escaped, nothing changed",
        }
    }
}

struct Verdict {
    by: Caught,
    /// First diagnostic, as (code, message).
    why: Option<(String, String)>,
}

fn judge(path: &str, trace: &str, limit: Duration) -> Verdict {
    for cmd in ["check", "test", "run"] {
        let o = tato(&[cmd, path], limit);
        if o.timed_out {
            return Verdict { by: Hung, why: None };
        }
        if !o.ok {
            let found: Vec<(String, String)> = blocks(&format!("{}\n{}", o.stdout, o.stderr)).iter().map(|b| headline(b)).map(|h| (h.0, h.1)).collect();
            let contract = found.iter().find(|f| f.0 == "E0403" || f.0 == "E0404");
            let by = match (cmd, contract) {
                ("check", _) => Compiler,
                (_, Some(_)) => Contract,
                _ => Test,
            };
            return Verdict { by, why: contract.or(found.first()).cloned() };
        }
        if cmd == "run" && o.stdout != trace {
            return Verdict { by: TraceChanged, why: None };
        }
    }
    Verdict { by: Silent, why: None }
}

fn shuffled(n: usize, seed: u64) -> Vec<usize> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut v: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
    v
}

struct Board<'a> {
    ms: &'a [Mutant],
    src: &'a str,
    done: Vec<Option<Verdict>>,
    ticker: Vec<usize>,
    drawn: usize,
}

impl Board<'_> {
    fn count(&self, by: Caught) -> usize {
        self.done.iter().flatten().filter(|v| v.by == by).count()
    }

    /// One line, with at most `n` characters of code before and after the edit.
    fn describe(&self, i: usize, n: usize) -> String {
        let m = &self.ms[i];
        if m.after.is_empty() {
            format!("{}:{} {} `{}`", m.place, m.line(self.src), m.kind, clip(&m.before, n.saturating_add(10)))
        } else if m.before.is_empty() {
            format!("{}:{} {}", m.place, m.line(self.src), m.kind)
        } else {
            format!("{}:{} `{}` became `{}`", m.place, m.line(self.src), clip(&m.before, n), clip(&m.after, n))
        }
    }

    fn draw(&mut self, elapsed: Duration) {
        let mut s = String::new();
        if self.drawn > 0 {
            s.push_str(&format!("\x1b[{}A", self.drawn));
        }
        let mut lines = vec![];
        for row in self.done.chunks(COLS) {
            let cells: Vec<String> = row
                .iter()
                .map(|d| match d {
                    Some(v) => paint(v.by.style(), "■"),
                    None => paint("\x1b[38;2;60;56;50m", "·"),
                })
                .collect();
            lines.push(format!("  {}", cells.join(" ")));
        }
        lines.push(String::new());
        let escaped = self.count(TraceChanged) + self.count(Silent);
        lines.push(format!(
            "  {}  {}  {}  {}  {}   {}",
            paint(BLUE, &format!("compiler {:>3}", self.count(Compiler))),
            paint(GREEN, &format!("contracts {:>3}", self.count(Contract))),
            paint(GOLD, &format!("tests {:>3}", self.count(Test))),
            paint(GREY, &format!("hung {:>3}", self.count(Hung))),
            paint(RED, &format!("escaped {:>3}", escaped)),
            paint(GREY, &format!("{:.1} s", elapsed.as_secs_f64())),
        ));
        lines.push(String::new());
        for k in 0..6 {
            lines.push(match self.ticker.iter().rev().nth(5 - k) {
                Some(&i) => {
                    let v = self.done[i].as_ref().unwrap();
                    let code = v.why.as_ref().map(|w| w.0.as_str()).unwrap_or(if v.by == Hung { "hung" } else { "escaped" });
                    format!("  {} {}", paint(v.by.style(), &format!("{:<7}", code)), paint(GREY, &clip(&self.describe(i, 34), 94)))
                }
                None => String::new(),
            });
        }
        for l in &lines {
            s.push_str("\x1b[2K");
            s.push_str(l);
            s.push('\n');
        }
        print!("{}", s);
        std::io::Write::flush(&mut std::io::stdout()).ok();
        self.drawn = lines.len();
    }
}

fn main() {
    let args = Args::parse();
    let src = read(FILE);
    let (items, errors) = tato::check_source(&src);
    if !errors.is_empty() {
        die(&format!("{} must check clean before it can be broken", FILE));
    }
    let every = args.number("--every", 1).max(1) as usize;
    let ms: Vec<Mutant> = mutants(&src, &items.unwrap(), GLOB).into_iter().step_by(every).collect();
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());

    println!("{}", paint(BOLD, "sabotage: break Raft, see who notices"));
    println!("{} edits to {}: every `{}` function and all three machines, one edit per build", thousands(ms.len()), FILE, GLOB);
    println!("{}", paint(GREY, "flipped comparisons, off-by-ones, swapped arguments, dropped cases, rewired transitions, clock reads"));
    println!("{}\n", paint(GREY, "contracts, rules and tests are left alone; each build goes through tato check, test and run"));
    pause(args.fast, 1800);

    warm_up();
    let drawing = fits(106, 19);
    let dir = Scratch::new("sabotage");
    let clean = dir.write("raft.tato", &src);
    let clean = clean.to_str().unwrap();
    let baseline = tato(&["test", clean], Duration::from_secs(60));
    let trace = tato(&["run", clean], Duration::from_secs(60));
    if !baseline.ok || !trace.ok {
        die(&format!("{} must pass its own tests before it can be broken", FILE));
    }
    let limit = (baseline.took * 20).max(Duration::from_secs(3));

    let order = shuffled(ms.len(), args.number("--seed", 1974));
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel::<(usize, Verdict)>();
    let start = Instant::now();
    let mut board = Board { ms: &ms, src: &src, done: (0..ms.len()).map(|_| None).collect(), ticker: vec![], drawn: 0 };
    std::thread::scope(|s| {
        for _ in 0..cores {
            let tx = tx.clone();
            let (next, order, ms, src, dir, trace) = (&next, &order, &ms, &src, &dir, &trace.stdout);
            s.spawn(move || {
                while let Some(&i) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let p = dir.write(&format!("{}.tato", i), &ms[i].apply(src));
                    tx.send((i, judge(p.to_str().unwrap(), trace, limit))).ok();
                }
            });
        }
        drop(tx);
        loop {
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok((i, v)) => {
                    board.done[i] = Some(v);
                    board.ticker.push(i);
                    while let Ok((i, v)) = rx.try_recv() {
                        board.done[i] = Some(v);
                        board.ticker.push(i);
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if drawing {
                board.draw(start.elapsed());
                std::thread::sleep(Duration::from_millis(30));
            }
        }
    });
    let took = start.elapsed();
    let n = ms.len();
    let escaped = board.count(TraceChanged) + board.count(Silent);
    println!();
    println!(
        "{}",
        paint(BOLD, &format!("{} of {} caught ({}%) in {:.1} s on {} cores", n - escaped, n, (n - escaped) * 100 / n.max(1), took.as_secs_f64(), cores))
    );
    for (by, what) in [
        (Compiler, "stopped by the compiler, before a line ran"),
        (Contract, "stopped by a contract at runtime"),
        (Test, "stopped by a test or a runtime error"),
        (Hung, "never finished and were killed"),
    ] {
        println!("  {} {}", paint(by.style(), &format!("{:>4}", board.count(by))), what);
    }
    println!(
        "  {} got away: {} changed the trace, {} changed nothing this scenario shows",
        paint(RED, &format!("{:>4}", escaped)),
        board.count(TraceChanged),
        board.count(Silent)
    );
    println!("{}", paint(GREY, "see them all: examples/demos/sabotage/run.sh --list"));

    if args.has("--list") {
        println!();
        for (i, v) in board.done.iter().enumerate() {
            let v = v.as_ref().unwrap();
            let why = v.why.as_ref().map(|w| format!("{} {}", w.0, w.1)).unwrap_or_default();
            println!("{} | {} | {}", v.by.name(), board.describe(i, usize::MAX), why);
        }
    }
    if args.value("--pick").is_some() {
        pick(&board, &order, args.number("--pick", 8) as usize);
    }
}

/// The first `n` caught edits in seeded order, at most one per function or machine: the faults fix-loop plants.
fn pick(board: &Board, order: &[usize], n: usize) {
    let mut places = BTreeSet::new();
    println!();
    for &i in order {
        let by = board.done[i].as_ref().unwrap().by;
        if by.escaped() || by == Hung || !places.insert(board.ms[i].place.clone()) {
            continue;
        }
        println!("# {}\n{}", by.name(), board.ms[i].id(board.src));
        if places.len() == n {
            break;
        }
    }
}
