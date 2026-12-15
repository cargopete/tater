//! What a tot costs: to spawn, to keep, to talk to.
//!
//!     cargo bench --bench tots --features jit
//!
//! `TOTS=100000000` adds a crowd of that size. Every crowd gets a process of its own, so that its memory is its own.

mod common;

use common::{print_machine, time};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};
use tato::jit::{Jit, NativeFn};
use tato::tots::{Addr, Cx, Flow, Runtime, Tot};

fn ns(d: Duration, n: usize) -> f64 {
    d.as_secs_f64() * 1e9 / n as f64
}

/// Resident memory of this process now.
fn rss() -> u64 {
    let o = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8(o.stdout).unwrap().trim().parse::<u64>().unwrap() * 1024
}

/// The most it ever was.
fn peak_rss() -> u64 {
    // SAFETY: `rusage` is plain numbers, and `getrusage` fills it in.
    let max = unsafe {
        let mut u: libc::rusage = std::mem::zeroed();
        assert_eq!(libc::getrusage(libc::RUSAGE_SELF, &mut u), 0);
        u.ru_maxrss as u64
    };
    if cfg!(target_os = "macos") {
        max
    } else {
        max * 1024
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn mb(b: u64) -> f64 {
    b as f64 / 1e6
}

struct Percentiles(Vec<u64>);

impl Percentiles {
    fn new(mut v: Vec<u64>) -> Self {
        v.sort_unstable();
        Percentiles(v)
    }
    fn at(&self, p: f64) -> u64 {
        self.0[((self.0.len() - 1) as f64 * p) as usize]
    }
}

impl std::fmt::Display for Percentiles {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "p50 {} ns, p99 {} ns, p99.9 {} ns, max {:.1} us", self.at(0.5), self.at(0.99), self.at(0.999), self.at(1.0) as f64 / 1e3)
    }
}

/// Holds one number, and adds what it is asked to it.
struct Adder(u64);

struct Ask {
    n: u64,
    reply: Addr<u64>,
}

impl Tot for Adder {
    type Msg = Ask;
    fn receive(&mut self, _: &mut Cx<'_, Self>, m: Ask) -> Flow {
        self.0 += m.n;
        let _ = m.reply.send(self.0);
        Flow::Stop
    }
}

/// Adds up `left` answers.
struct Collect {
    left: usize,
    sum: u64,
    done: Sender<u64>,
}

impl Tot for Collect {
    type Msg = u64;
    fn receive(&mut self, _: &mut Cx<'_, Self>, n: u64) -> Flow {
        self.sum += n;
        self.left -= 1;
        if self.left > 0 {
            return Flow::Continue;
        }
        self.done.send(self.sum).unwrap();
        Flow::Stop
    }
}

/// Spawns from inside the runtime, and reports how long that took it.
struct Parent {
    n: usize,
    out: Sender<(Duration, Vec<Addr<Ask>>)>,
}

impl Tot for Parent {
    type Msg = ();
    fn start(&mut self, cx: &mut Cx<'_, Self>) -> Flow {
        let mut kids = Vec::with_capacity(self.n);
        let (d, ()) = time(|| (0..self.n).for_each(|i| kids.push(cx.spawn(Adder(i as u64)))));
        self.out.send((d, kids)).unwrap();
        Flow::Stop
    }
    fn receive(&mut self, _: &mut Cx<'_, Self>, _: ()) -> Flow {
        Flow::Stop
    }
}

/// Reports when it first ran.
struct Stamp(Sender<Instant>);

impl Tot for Stamp {
    type Msg = ();
    fn start(&mut self, _: &mut Cx<'_, Self>) -> Flow {
        self.0.send(Instant::now()).unwrap();
        Flow::Stop
    }
    fn receive(&mut self, _: &mut Cx<'_, Self>, _: ()) -> Flow {
        Flow::Stop
    }
}

/// Spawns the next one and ends.
struct Link {
    left: usize,
    done: Option<Sender<Instant>>,
}

impl Tot for Link {
    type Msg = ();
    fn start(&mut self, cx: &mut Cx<'_, Self>) -> Flow {
        let done = self.done.take();
        match self.left {
            0 => done.unwrap().send(Instant::now()).unwrap(),
            n => drop(cx.spawn(Link { left: n - 1, done })),
        }
        Flow::Stop
    }
    fn receive(&mut self, _: &mut Cx<'_, Self>, _: ()) -> Flow {
        Flow::Stop
    }
}

fn spawning(n: usize) {
    println!("\nspawn, {} at a time, what the spawner pays (allocate, count, queue), median of 5:", n);
    for workers in [1, all()] {
        let mut runs = [vec![], vec![], vec![]];
        for _ in 0..5 {
            let rt = Runtime::with_workers(workers);
            let mut kept = Vec::with_capacity(n);
            let t = Instant::now();
            (0..n).for_each(|i| kept.push(rt.spawn(Adder(i as u64))));
            let outside = t.elapsed();
            rt.wait_quiet();
            let ran = t.elapsed();
            let (out, rx) = channel();
            rt.spawn(Parent { n, out });
            let (inside, kids) = rx.recv().unwrap();
            for (r, d) in runs.iter_mut().zip([outside, inside, ran]) {
                r.push(ns(d, n));
            }
            rt.wait_quiet();
            drop((kept, kids));
        }
        let [outside, inside, ran] = runs.map(median);
        println!("  {:>2} worker(s): {:>4.0} ns from a thread, {:>4.0} ns from a tot; {:>4.0} ns until all have run and parked", workers, outside, inside, ran);
    }

    // One at a time, to see the tail. The clock itself costs something and ticks in steps, so print both.
    let clock = Percentiles::new((0..n).map(|_| time(|| ()).0.as_nanos() as u64).collect());
    let rt = Runtime::new();
    let mut kept = Vec::with_capacity(n);
    let each = Percentiles::new((0..n).map(|i| time(|| kept.push(rt.spawn(Adder(i as u64)))).0.as_nanos() as u64).collect());
    let over = each.0.iter().filter(|d| **d >= 1000).count();
    println!("  one by one:   {}; {:.2}% took 1 us or more", each, over as f64 * 100.0 / n as f64);
    println!("  empty timing: {}", clock);

    println!("\nspawn until it runs:");
    let (tx, rx) = channel();
    let parked = std::thread::spawn({
        let tx = tx.clone();
        move || loop {
            std::thread::park();
            if tx.send(Instant::now()).is_err() {
                return;
            }
        }
    });
    let since = |t: Instant| rx.recv().unwrap().saturating_duration_since(t).as_nanos() as u64;
    let (mut tot, mut thread) = (vec![], vec![]);
    for _ in 0..5_000 {
        // Turn by turn, so that both see the same machine.
        rt.wait_quiet();
        std::thread::sleep(Duration::from_micros(200));
        let t = Instant::now();
        rt.spawn(Stamp(tx.clone()));
        tot.push(since(t));
        std::thread::sleep(Duration::from_micros(200));
        let t = Instant::now();
        parked.thread().unpark();
        thread.push(since(t));
    }
    println!("  every worker asleep:                {}", Percentiles::new(tot));
    println!("  a parked thread, just to compare:   {}", Percentiles::new(thread));
    drop(rx);
    parked.thread().unpark();
    parked.join().unwrap();
    for workers in [1, all()] {
        let runs = (0..5).map(|_| {
            let rt = Runtime::with_workers(workers);
            let (tx, rx) = channel();
            let t = Instant::now();
            rt.spawn(Link { left: n, done: Some(tx) });
            ns(rx.recv().unwrap() - t, n)
        });
        println!("  by a tot, which then ends, {:>2} worker(s): {:.0} ns on average, median of 5", workers, median(runs.collect()));
    }
}

fn all() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// What one crowd took: bytes while all were parked, bytes at the peak, seconds to spawn and to ask.
struct Crowd {
    held: u64,
    peak: u64,
    spawn: f64,
    ask: f64,
}

/// Spawns `n` tots, lets them all park, then asks each a question and waits for every answer.
fn crowd<T: Tot>(n: usize, new: impl Fn(u64) -> T, ask: impl Fn(u64, Addr<u64>) -> T::Msg) -> Crowd {
    let rt = Runtime::new();
    let before = rss();
    let mut addrs: Vec<Addr<T::Msg>> = Vec::with_capacity(n);
    let (spawned, ()) = time(|| {
        (0..n).for_each(|i| addrs.push(rt.spawn(new(i as u64))));
        rt.wait_quiet();
    });
    assert_eq!(rt.live(), n as u64, "all of them are alive at once");
    let held = rss() - before;
    let (done, rx) = channel();
    let (asked, sum) = time(|| {
        let collect = rt.spawn(Collect { left: n, sum: 0, done });
        for a in &addrs {
            a.send(ask(1, collect.clone())).ok().unwrap();
        }
        rx.recv().unwrap()
    });
    assert_eq!(sum, answers(n), "every tot answered");
    rt.wait_quiet();
    assert_eq!((rt.live(), rt.panics()), (0, 0));
    Crowd { held, peak: peak_rss(), spawn: spawned.as_secs_f64(), ask: asked.as_secs_f64() }
}

/// Number `i` starts with `i` and is asked to add one.
fn answers(n: usize) -> u64 {
    (0..n as u64).sum::<u64>() + n as u64
}

/// As `Adder`, with some of its state in its arena.
struct InArena(Adder);

impl Tot for InArena {
    type Msg = Ask;
    fn start(&mut self, cx: &mut Cx<'_, Self>) -> Flow {
        black_box(cx.arena().alloc_slice_fill_copy(100, 1u8));
        Flow::Continue
    }
    fn receive(&mut self, cx: &mut Cx<'_, Self>, m: Ask) -> Flow {
        let _ = m.reply.send(self.0 .0 + m.n);
        black_box(cx.arena().alloc(m.n));
        Flow::Stop
    }
}

/// As `Adder`, but what it does with a message is a compiled tato function.
struct Tato {
    state: i64,
    step: NativeFn<'static>,
}

const STEP: &str = "fn step(state: Int, n: Int) -> Int requires n > 0 ensures result > state { state + n }\n";

impl Tot for Tato {
    type Msg = Ask;
    fn receive(&mut self, _: &mut Cx<'_, Self>, m: Ask) -> Flow {
        self.state = self.step.call(&[self.state, m.n as i64]).expect("contract holds");
        let _ = m.reply.send(self.state as u64);
        Flow::Stop
    }
}

fn one_crowd(kind: &str, n: usize) -> Crowd {
    match kind {
        "number" => crowd(n, Adder, |n, reply| Ask { n, reply }),
        "arena" => crowd(n, |i| InArena(Adder(i)), |n, reply| Ask { n, reply }),
        "native" => {
            // The tots need it for as long as the process lives.
            let items = tato::check_source(STEP).0.unwrap();
            let jit: &'static Jit = Box::leak(Box::new(Jit::compile(STEP, &items).unwrap()));
            let step = jit.function("step").expect("compiles");
            crowd(n, move |i| Tato { state: i as i64, step }, |n, reply| Ask { n, reply })
        }
        "tokio" => tokio_crowd(n),
        _ => panic!("no crowd called {}", kind),
    }
}

/// In a process of its own.
fn run_crowd(kind: &str, n: usize) -> Crowd {
    let exe = std::env::current_exe().unwrap();
    let o = std::process::Command::new(exe).env("CROWD", format!("{} {}", kind, n)).stderr(std::process::Stdio::inherit()).output().unwrap();
    assert!(o.status.success(), "{} {}: {}", kind, n, o.status);
    let out = String::from_utf8(o.stdout).unwrap();
    let v: Vec<f64> = out.split_whitespace().map(|w| w.parse().unwrap()).collect();
    Crowd { held: v[0] as u64, peak: v[1] as u64, spawn: v[2], ask: v[3] }
}

fn crowds(extra: Option<usize>) {
    println!("\neverybody alive at once, {} workers, a new process each time, median of 5:", all());
    println!("  {:<30} {:>10} {:>9} {:>9} {:>16} {:>16}", "", "alive", "B each", "peak RSS", "spawn and park", "ask and answer");
    let number = "one number of state";
    let crowds = [
        ("number", number, 1_000_000),
        ("arena", "and 100 bytes of arena", 1_000_000),
        ("native", "running native tato code", 1_000_000),
        ("tokio", "tokio task, unbounded mailbox", 1_000_000),
        ("number", number, 10_000_000),
    ];
    for (kind, what, n) in crowds.into_iter().chain(extra.map(|n| ("number", number, n))) {
        let runs: Vec<Crowd> = (0..if n > 10_000_000 { 1 } else { 5 }).map(|_| run_crowd(kind, n)).collect();
        let of = |f: &dyn Fn(&Crowd) -> f64| median(runs.iter().map(f).collect());
        let per = |s: f64| format!("{:.2} s, {:.0} ns", s, s * 1e9 / n as f64);
        println!(
            "  {:<30} {:>10} {:>9.0} {:>6.0} MB {:>16} {:>16}",
            what,
            n,
            of(&|c| c.held as f64) / n as f64,
            mb(of(&|c| c.peak as f64) as u64),
            per(of(&|c| c.spawn)),
            per(of(&|c| c.ask))
        );
    }
    println!("  (B each is what the parked crowd holds, with a 16 byte address for each tot, or 8 for a tokio sender)");
}

/// Plays ping-pong, and reports when the rally is over.
struct Player {
    other: Option<Addr<Ball>>,
    done: Sender<Instant>,
}

enum Ball {
    Meet(Addr<Ball>),
    Play(usize),
}

impl Tot for Player {
    type Msg = Ball;
    fn receive(&mut self, _: &mut Cx<'_, Self>, m: Ball) -> Flow {
        match m {
            Ball::Meet(a) => self.other = Some(a),
            Ball::Play(0) => self.done.send(Instant::now()).unwrap(),
            Ball::Play(n) => drop(self.other.as_ref().unwrap().send(Ball::Play(n - 1))),
        }
        Flow::Continue
    }
}

fn talking() {
    println!("\none message, tot to tot (allocate, send, wake, schedule, receive), median of 5:");
    let rallies = |workers: usize, pairs: usize, n: usize| {
        let runs = (0..5).map(|_| {
            let rt = Runtime::with_workers(workers);
            let (done, rx) = channel();
            let new = || rt.spawn(Player { other: None, done: done.clone() });
            let games: Vec<_> = (0..pairs).map(|_| (new(), new())).collect();
            for (a, b) in &games {
                a.send(Ball::Meet(b.clone())).ok().unwrap();
                b.send(Ball::Meet(a.clone())).ok().unwrap();
            }
            rt.wait_quiet();
            let t = Instant::now();
            games.iter().for_each(|(a, _)| a.send(Ball::Play(n)).ok().unwrap());
            let d = (0..pairs).map(|_| rx.recv().unwrap()).max().unwrap() - t;
            ns(d, pairs * n)
        });
        median(runs.collect())
    };
    let n = 1_000_000;
    println!("  one rally, 1 worker:    {:>4.0} ns", rallies(1, 1, n));
    println!("  one rally, {:>2} workers:  {:>4.0} ns", all(), rallies(all(), 1, n));
    let pairs = 10 * all();
    let each = rallies(all(), pairs, n / 10);
    println!("  {} rallies, {} workers: {:.1} ns per message over all, {:.0}M messages/s", pairs, all(), each, 1e3 / each);
}

type TokioAsk = (u64, tokio::sync::mpsc::UnboundedSender<u64>);

/// The same conversation between tokio tasks with an unbounded mailbox each.
fn tokio_crowd(n: usize) -> Crowd {
    use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};
    static WAITING: AtomicUsize = AtomicUsize::new(0);
    let rt = tokio::runtime::Builder::new_multi_thread().build().unwrap();
    let before = rss();
    let mut addrs: Vec<UnboundedSender<TokioAsk>> = Vec::with_capacity(n);
    let (spawned, ()) = time(|| {
        for i in 0..n as u64 {
            let (tx, mut rx) = unbounded_channel::<TokioAsk>();
            rt.spawn(async move {
                // Just before it parks: close enough, and tokio has no `wait_quiet`.
                WAITING.fetch_add(1, Ordering::Relaxed);
                if let Some((n, reply)) = rx.recv().await {
                    let _ = reply.send(i + n);
                }
            });
            addrs.push(tx);
        }
        while WAITING.load(Ordering::Relaxed) < n {
            std::thread::yield_now();
        }
    });
    let held = rss() - before;
    let (asked, sum) = time(|| {
        let (tx, mut rx) = unbounded_channel();
        for a in &addrs {
            a.send((1, tx.clone())).ok().unwrap();
        }
        (0..n).map(|_| rx.blocking_recv().unwrap()).sum::<u64>()
    });
    assert_eq!(sum, answers(n), "every task answered");
    Crowd { held, peak: peak_rss(), spawn: spawned.as_secs_f64(), ask: asked.as_secs_f64() }
}

/// What it costs to start the other things one could start.
fn yardsticks() {
    println!("\nfor comparison, from a thread, median of 5:");
    let n = 2_000;
    let threads = (0..5).map(|_| {
        let (d, hs) = time(|| (0..n).map(|_| std::thread::spawn(std::thread::park)).collect::<Vec<_>>());
        for h in hs {
            h.thread().unpark();
            h.join().unwrap();
        }
        ns(d, n)
    });
    println!("  std::thread::spawn:       {:>5.0} ns ({} alive)", median(threads.collect()), n);
    let n = 1_000_000;
    let tasks = (0..5).map(|_| {
        let rt = tokio::runtime::Builder::new_multi_thread().build().unwrap();
        ns(time(|| (0..n).for_each(|i| drop(rt.spawn(async move { black_box(i) })))).0, n)
    });
    println!("  tokio::spawn, empty task: {:>5.0} ns ({} in a row)", median(tasks.collect()), n);
}

fn main() {
    if let Ok(s) = std::env::var("CROWD") {
        let (kind, n) = s.split_once(' ').unwrap();
        let c = one_crowd(kind, n.parse().unwrap());
        return println!("{} {} {} {}", c.held, c.peak, c.spawn, c.ask);
    }
    print_machine();
    spawning(1_000_000);
    crowds(std::env::var("TOTS").ok().map(|s| s.parse().expect("TOTS is a number")));
    talking();
    yardsticks();
}
