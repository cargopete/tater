//! A tot stands on every square of the field and knows its four neighbours, nothing else. Whoever hears of a shorter
//! way to a potato remembers it and tells the neighbours. When nobody has news left, everybody knows.

use crate::common::*;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tato::diag::{render_human, Diag};
use tato::jit::{Jit, NativeFn};
use tato::tots::{Addr, Cx, Flow, Runtime, Tot};

const SOURCE: &str = "examples/demos/million-tots/hear.tato";
/// Steps of a tot that has heard nothing yet. Further than any way through the field.
const FAR: u32 = (1 << 24) - 1;
const NOBODY: u32 = u32::MAX;

/// The picture, in dots. A character holds two, one above the other.
const ACROSS: usize = 104;
const DOWN: usize = 58;

/// Where nobody stands. Stencilled like on a potato crate, so that there is a way into every letter.
const HEDGE: [&str; 14] = [
    "#########.....###.....#########....##.##..",
    "#########....#####....#########...###.###.",
    "#########...#######...#########..####.####",
    "...###.....####.####.....###.....###...###",
    "...###.....###...###.....###.....###...###",
    "...###.....###...###.....###.....###...###",
    "...###.....###...###.....###.....###...###",
    "...###.....###...###.....###.....###...###",
    "...###.....####.####.....###.....###...###",
    "...###.....####.####.....###.....###...###",
    "...###.....###...###.....###.....###...###",
    "...###.....###...###.....###.....####.####",
    "...###.....###...###.....###......###.###.",
    "...###.....###...###.....###.......##.##..",
];

enum Msg {
    Meet(Box<[Option<Addr<Msg>>; 4]>),
    /// One has landed on your square.
    Potato {
        round: u32,
    },
    /// From a neighbour: how far it is from there.
    News {
        round: u32,
        steps: u32,
    },
    GoHome,
}

/// What all tots share: the function they run, and a board that they write to and only the audience reads.
struct World {
    /// Where `hear` came from, to point at when its contract fails.
    file: String,
    src: String,
    hear: NativeFn<'static>,
    board: Vec<AtomicU64>,
}

impl World {
    /// A contract failed: the first tot to notice says so, and that is the end of it.
    fn stop(&self, d: &Diag) -> ! {
        static FIRST: Mutex<()> = Mutex::new(());
        let _keep = FIRST.lock();
        eprintln!("\n{}", render_human(d, &self.file, &self.src));
        std::process::exit(1)
    }
}

struct Farmer {
    world: &'static World,
    me: u32,
    round: u32,
    steps: u32,
    heard: u32,
    near: [Option<Addr<Msg>>; 4],
}

impl Tot for Farmer {
    type Msg = Msg;

    fn receive(&mut self, _: &mut Cx<'_, Self>, msg: Msg) -> Flow {
        match msg {
            Msg::Meet(near) => self.near = *near,
            Msg::Potato { round } => {
                self.begin(round);
                self.learn(0);
            }
            Msg::News { round, steps } => {
                self.begin(round);
                self.heard += 1;
                let best = self.world.hear.call(&[self.steps as i64, steps as i64]).unwrap_or_else(|d| self.world.stop(&d));
                self.learn(best as u32);
            }
            Msg::GoHome => return Flow::Stop,
        }
        Flow::Continue
    }
}

impl Farmer {
    /// Forgets the last round when a message from a new one arrives.
    fn begin(&mut self, round: u32) {
        if round != self.round {
            (self.round, self.steps, self.heard) = (round, FAR, 0);
        }
    }

    fn learn(&mut self, steps: u32) {
        let news = steps < self.steps;
        self.steps = steps;
        self.world.board[self.me as usize].store(Entry { round: self.round, steps, heard: self.heard }.pack(), Ordering::Relaxed);
        if news {
            for n in self.near.iter().flatten() {
                let _ = n.send(Msg::News { round: self.round, steps });
            }
        }
    }
}

/// A tot's line on the board, packed into one word so that it is never half written.
#[derive(Clone, Copy)]
struct Entry {
    round: u32,
    steps: u32,
    heard: u32,
}

impl Entry {
    fn pack(self) -> u64 {
        (self.round as u64 & 0xffff) << 48 | (self.heard.min(FAR) as u64) << 24 | self.steps as u64
    }
    fn of(word: u64, round: u32) -> Option<Entry> {
        (word >> 48 == round as u64).then_some(Entry { round, steps: word as u32 & FAR, heard: (word >> 24) as u32 & FAR })
    }
}

struct Field {
    /// Squares per dot of the picture, each way.
    dot: usize,
    wide: usize,
    /// Who stands on each square, row by row.
    squares: Vec<u32>,
    /// The square each tot stands on.
    places: Vec<u32>,
}

impl Field {
    /// Exactly `n` tots around the letters, in the smallest field that the picture can show whole. A field with no room
    /// for the letters goes without: they would cut it in two.
    fn new(n: usize) -> Field {
        let hedge: usize = HEDGE.iter().map(|l| l.matches('#').count()).sum();
        let room = |dot: usize, letters: usize| (n + letters * hedge * 4 * dot * dot).div_ceil(ACROSS * dot);
        let dot = (1..).find(|dot| room(*dot, 1) <= DOWN * dot).expect("some field is big enough");
        let letters = room(dot, 1) >= (HEDGE.len() + 2) * 2 * dot;
        let (wide, high) = (ACROSS * dot, room(dot, letters as usize));
        let mut f = Field { dot, wide, squares: vec![NOBODY; wide * high], places: Vec::with_capacity(n) };
        let free = (0..wide * high).filter(|at| !(letters && is_hedge(at % wide, at / wide, high, 2 * dot)));
        for (tot, at) in free.take(n).enumerate() {
            f.squares[at] = tot as u32;
            f.places.push(at as u32);
        }
        f
    }

    fn near(&self, tot: u32) -> [Option<u32>; 4] {
        let at = self.places[tot as usize] as usize;
        let (x, w) = (at % self.wide, self.wide);
        let who = |free: bool, at: usize| if free { self.squares.get(at).copied().filter(|t| *t != NOBODY) } else { None };
        [who(x > 0, at.wrapping_sub(1)), who(x + 1 < w, at + 1), who(at >= w, at.wrapping_sub(w)), who(true, at + w)]
    }

    /// The same answers from one plain breadth-first search.
    fn search(&self, potatoes: &[u32]) -> Vec<u32> {
        let mut steps = vec![FAR; self.places.len()];
        potatoes.iter().for_each(|p| steps[*p as usize] = 0);
        let mut queue: VecDeque<u32> = potatoes.iter().copied().collect();
        while let Some(t) = queue.pop_front() {
            for n in self.near(t).into_iter().flatten() {
                if steps[n as usize] == FAR {
                    steps[n as usize] = steps[t as usize] + 1;
                    queue.push_back(n);
                }
            }
        }
        steps
    }

    /// Every dot is one tot out of `dot` by `dot`, as it is at this moment.
    fn draw(&self, world: &World, round: u32) -> String {
        let colour = |x: usize, y: usize| {
            let at = (y * self.dot + self.dot / 2) * self.wide + x * self.dot + self.dot / 2;
            match self.squares.get(at) {
                None | Some(&NOBODY) => (23, 21, 19),
                Some(&t) => Entry::of(world.board[t as usize].load(Ordering::Relaxed), round).map_or((58, 49, 42), |e| shade(e.steps as usize / self.dot)),
            }
        };
        let mut s = String::new();
        for row in 0..self.rows() {
            let mut last = None;
            s.push_str("  ");
            for x in 0..ACROSS {
                let (top, low) = (colour(x, 2 * row), colour(x, 2 * row + 1));
                if last != Some((top, low)) {
                    let _ = write!(s, "\x1b[38;2;{};{};{};48;2;{};{};{}m", top.0, top.1, top.2, low.0, low.1, low.2);
                    last = Some((top, low));
                }
                s.push('▀');
            }
            s.push_str("\x1b[0m\n");
        }
        s
    }

    /// Lines of text in the picture.
    fn rows(&self) -> usize {
        (self.squares.len() / self.wide).div_ceil(2 * self.dot)
    }
}

/// `unit` squares to each character of the stencil, in the middle of the field.
fn is_hedge(x: usize, y: usize, high: usize, unit: usize) -> bool {
    let (left, top) = (5 * unit, (high - HEDGE.len() * unit) / 2);
    let (Some(x), Some(y)) = (x.checked_sub(left), y.checked_sub(top)) else { return false };
    HEDGE.get(y / unit).and_then(|l| l.as_bytes().get(x / unit)) == Some(&b'#')
}

/// Rings around each potato, two dots wide, from bright to dark.
fn shade(dots: usize) -> (u8, u8, u8) {
    const STOPS: [(f64, f64, f64); 5] = [(255.0, 240.0, 190.0), (233.0, 178.0, 60.0), (226.0, 88.0, 62.0), (120.0, 58.0, 78.0), (52.0, 62.0, 92.0)];
    const FADE: f64 = 36.0;
    let ring = dots / 2;
    let t = (ring as f64 / FADE).min(0.999) * (STOPS.len() - 1) as f64;
    let (a, b) = (STOPS[t as usize], STOPS[t as usize + 1]);
    let dim = if ring.is_multiple_of(2) { 1.0 } else { 0.86 };
    let mix = |a: f64, b: f64| ((a + (b - a) * t.fract()) * dim) as u8;
    (mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

/// Resident memory of this process, as the system sees it.
fn memory() -> usize {
    let o = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output();
    o.ok().and_then(|o| String::from_utf8(o.stdout).ok()?.trim().parse::<usize>().ok()).map_or(0, |kb| kb * 1024)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

pub fn run(args: &Args) {
    let n = args.number("--tots", 1_000_000) as usize;
    let rounds = args.number("--rounds", 12) as u32;
    let mut seed = args.number("--seed", 1974).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    if !(1_000..=20_000_000).contains(&n) || !(1..=60_000).contains(&rounds) {
        die("--tots takes 1000 to 20000000, and --rounds 1 to 60000");
    }
    println!("{}", paint(BOLD, &format!("{} tots: how far is the nearest potato?", thousands(n))));

    let file = args.value("--hear").unwrap_or(SOURCE).to_string();
    let name = file.rsplit('/').next().unwrap_or(&file).to_string();
    let src = read(&file);
    let start = Instant::now();
    let hear = compile(&file, &src);
    let compiled = start.elapsed();
    let lead = if introduce(&src, args.fast) { "" } else { "each one knows its four neighbours; " };
    println!("{}", paint(GREY, &format!("{}{} was checked and compiled to native code in {:.1} ms", lead, name, ms(compiled))));

    let field = Field::new(n);
    let world: &'static World = Box::leak(Box::new(World { file, src, hear, board: (0..n).map(|_| AtomicU64::new(0)).collect() }));
    let rt = args.value("--cores").map_or_else(Runtime::new, |_| Runtime::with_workers(args.number("--cores", 1).max(1) as usize));
    let before = memory();
    let start = Instant::now();
    let new = |me| Farmer { world, me, round: 0, steps: FAR, heard: 0, near: [const { None }; 4] };
    let tots: Vec<Addr<Msg>> = (0..n as u32).map(|me| rt.spawn(new(me))).collect();
    rt.wait_quiet();
    let spawned = start.elapsed();
    for (i, t) in tots.iter().enumerate() {
        let near = field.near(i as u32).map(|n| n.map(|n| tots[n as usize].clone()));
        let _ = t.send(Msg::Meet(Box::new(near)));
    }
    rt.wait_quiet();
    let met = start.elapsed() - spawned;
    let used = memory().saturating_sub(before) as f64;
    println!("{} spawned in {:.0} ms, and introduced to each other in {:.0} ms", paint(GOLD, &format!("{} tots", thousands(n))), ms(spawned), ms(met));
    println!("{} alive at once on {} cores, in {:.0} MB: {:.0} bytes each\n", thousands(rt.live() as usize), rt.workers(), used / 1e6, used / n as f64);
    pause(args.fast, 1200);

    let mut screen = Screen::new(&field);
    let (mut messages, mut busy, mut wrong) = (0, Duration::ZERO, 0);
    for round in 1..=rounds {
        let potatoes: Vec<u32> = (0..1 + round % 4)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed % n as u64) as u32
            })
            .collect();
        let what = format!("round {:>2}  {} {:<8}", round, potatoes.len(), if potatoes.len() == 1 { "potato" } else { "potatoes" });
        let took = flood(&rt, &tots, &potatoes, round, || screen.frame(world, round, &what));
        let board: Vec<Option<Entry>> = world.board.iter().map(|w| Entry::of(w.load(Ordering::Relaxed), round)).collect();
        let heard = board.iter().flatten().map(|e| e.heard as usize).sum();
        wrong += field.search(&potatoes).iter().zip(&board).filter(|(want, got)| got.is_none_or(|e| e.steps != **want)).count();
        messages += heard;
        busy += took;
        screen.last(world, round, &format!("{} {:>11} messages {:>5.0} ms  everybody knows", what, thousands(heard), ms(took)));
        pause(args.fast, 450);
    }
    screen.end();

    let secs = busy.as_secs_f64();
    println!("{} in {:.2} s: {:.0} million a second", paint(GOLD, &format!("{} messages", thousands(messages))), secs, messages as f64 / secs / 1e6);
    println!("every one of them went through compiled tato, contract included");
    println!("{} answers compared with a plain search of the whole field: {} wrong", thousands(n * rounds as usize), thousands(wrong));
    tots.iter().for_each(|t| drop(t.send(Msg::GoHome)));
    rt.wait_quiet();
    if wrong > 0 || rt.live() != 0 || rt.panics() != 0 {
        println!("{}", paint(RED, &format!("{} tots did not go home, {} crashed", rt.live(), rt.panics())));
        std::process::exit(1);
    }
}

fn compile(file: &str, src: &str) -> NativeFn<'static> {
    let (items, problems) = tato::check_source(src);
    if let Some(d) = problems.first() {
        die(&render_human(d, file, src));
    }
    let jit = Jit::compile(src, &items.unwrap_or_default()).unwrap_or_else(|e| die(&e));
    // The tots need it for as long as the process lives.
    let jit: &'static Jit = Box::leak(Box::new(jit));
    jit.function("hear").unwrap_or_else(|| die("`hear` did not compile"))
}

/// Shows the code that every tot runs. In a terminal it makes way for the picture after a while. Returns whether it stays.
fn introduce(src: &str, fast: bool) -> bool {
    println!("{}\n", paint(GREY, "each one knows its four neighbours, and runs this on every message:"));
    let code: Vec<&str> = src.lines().take_while(|l| !l.is_empty()).collect();
    code.iter().for_each(|l| println!("  {}", l));
    pause(fast, 4000);
    let stays = fast || !is_tty();
    if stays {
        println!();
    } else {
        print!("\x1b[{}A\x1b[J", code.len() + 2);
    }
    stays
}

/// Drops the potatoes and waits until nobody has news left. Calls `frame` some thirty times a second meanwhile.
fn flood(rt: &Runtime, tots: &[Addr<Msg>], potatoes: &[u32], round: u32, mut frame: impl FnMut()) -> Duration {
    let (done, quiet) = channel();
    std::thread::scope(|s| {
        let start = Instant::now();
        potatoes.iter().for_each(|p| drop(tots[*p as usize].send(Msg::Potato { round })));
        s.spawn(move || {
            rt.wait_quiet();
            done.send(start.elapsed())
        });
        loop {
            match quiet.recv_timeout(Duration::from_millis(33)) {
                Ok(took) => return took,
                Err(RecvTimeoutError::Timeout) => frame(),
                Err(RecvTimeoutError::Disconnected) => die("the runtime stopped"),
            }
        }
    })
}

/// The picture with a line under it, each drawn over the one before. Without a terminal, only the last line of a round.
struct Screen<'f> {
    field: &'f Field,
    picture: bool,
    drawn: bool,
}

impl Screen<'_> {
    fn new(field: &Field) -> Screen<'_> {
        Screen { field, picture: std::env::var_os("NO_COLOR").is_none() && fits(ACROSS + 2, field.rows() + 3), drawn: false }
    }

    fn frame(&mut self, world: &World, round: u32, line: &str) {
        if self.picture {
            let back = if self.drawn { format!("\r\x1b[{}A", self.field.rows() + 1) } else { String::new() };
            print!("{}{}\n  {}\x1b[K", back, self.field.draw(world, round), line);
            std::io::stdout().flush().ok();
            self.drawn = true;
        }
    }

    fn last(&mut self, world: &World, round: u32, line: &str) {
        match self.picture {
            true => self.frame(world, round, line),
            false => println!("{}", line),
        }
    }

    fn end(&self) {
        println!("{}", if self.picture { "\n" } else { "" });
    }
}
