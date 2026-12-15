//! arena: eight tots answer the same task, a verify block checks every answer, and the best one wins.

#[path = "../common/mod.rs"]
mod common;

use common::tot::{self, fenced, Recording, Tot};
use common::*;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const DIR: &str = "examples/demos/arena";
const RECORDING: &str = "examples/demos/arena/arena.json";
const ROUNDS: usize = 3;
/// The tots are told 10 seconds. Live runs get 20 to allow for noise; replays get far more, so that a slow machine
/// ends up with the same result.
const LIVE_LIMIT: Duration = Duration::from_secs(20);
const REPLAY_LIMIT: Duration = Duration::from_secs(180);
const MAP: (usize, usize) = (44, 16);

/// What `main` in the verify block calls, and the same call without the contract around it.
const CHECKED: &str = "let order = arena_tour(arena_map());";
const UNCHECKED: &str = "let order = tour(arena_map());";

const LINEUP: [(&str, &str); 8] =
    [("haiku", "low"), ("haiku", "low"), ("haiku", "medium"), ("haiku", "high"), ("sonnet", "low"), ("sonnet", "medium"), ("opus", "low"), ("opus", "medium")];

#[derive(Clone, PartialEq)]
enum State {
    Thinking,
    /// Line number and text of the line being written.
    Writing(usize, String),
    Verifying,
    SentBack(String),
    Out(String),
    /// Route length in units of 100 m, and the route.
    Scored(i64, Vec<usize>),
}

#[derive(Clone)]
struct Lane {
    name: String,
    who: String,
    round: usize,
    state: State,
    /// Model time so far, in milliseconds. Breaks ties: first to the same route wins.
    clock: u64,
}

struct Judged {
    /// `tato check` had nothing to say.
    checked: bool,
    codes: Vec<String>,
    /// What goes back to the tot.
    report: String,
    headline: String,
    score: Option<(i64, Vec<usize>)>,
}

fn program(candidate: &str) -> String {
    format!("{}\n{}\n{}", candidate, read(&format!("{}/given.tato", DIR)), read(&format!("{}/verify.tato", DIR)))
}

/// check, then the verify block's tests, then the hidden map.
fn judge(dir: &Scratch, name: &str, candidate: &str, limit: Duration) -> Judged {
    let p = dir.write(&format!("{}.tato", name), &program(candidate));
    for cmd in ["check", "test", "run"] {
        let o = tato(&[cmd, p.to_str().unwrap()], limit);
        if o.ok && cmd != "run" {
            continue;
        }
        if o.ok {
            let mut lines = o.stdout.lines();
            let len = lines.next().and_then(|l| l.parse().ok());
            let order: Vec<usize> = lines.next().unwrap_or("").trim_matches(['[', ']']).split(", ").filter_map(|n| n.parse().ok()).collect();
            return Judged { checked: true, codes: vec![], report: String::new(), headline: String::new(), score: len.map(|l| (l, order)) };
        }
        let found = blocks(&format!("{}\n{}", o.stdout, o.stderr));
        let mut codes: Vec<String> = found.iter().map(|b| headline(b).0).collect();
        let mut line = found.first().map(|b| headline(b)).map(|(c, m, _)| format!("{} {}", c, m)).unwrap_or_default();
        let mut report = found.join("\n\n");
        if o.timed_out {
            codes = vec!["timeout".into()];
            line = "ran out of time".into();
            report = "The run was stopped because it took too long.".into();
        }
        return Judged { checked: cmd != "check", codes, report: format!("$ tato {}\n{}", cmd, report), headline: line, score: None };
    }
    unreachable!("run always returns")
}

fn first_prompt() -> String {
    format!("{}\n{}```tato\n{}```\n", tot::primer(), read(&format!("{}/task.md", DIR)), read(&format!("{}/given.tato", DIR)))
}

fn next_prompt(code: &str, report: &str) -> String {
    format!(
        "{}\n# Your last file\n\n```tato\n{}```\n\n# It was rejected\n\n{}\n\nReply with the whole corrected file in a single code block.\n",
        first_prompt(),
        code,
        report
    )
}

struct Show {
    lanes: Vec<Lane>,
    /// Lines for pipes and tests; a terminal gets the board instead.
    plain: bool,
    best: Option<usize>,
}

impl Show {
    fn set(&mut self, i: usize, state: State) {
        self.lanes[i].state = state;
        let l = &self.lanes[i];
        let event = match &l.state {
            State::SentBack(why) => Some(format!("round {}: {}, sent back", l.round, why)),
            State::Out(why) => Some(format!("out: {}", why)),
            State::Scored(len, _) => Some(format!("verified, {}", km(*len))),
            _ => None,
        };
        if let (true, Some(e)) = (self.plain, event) {
            println!("  {}  {:<14} {}", l.name, l.who, clip(&e, 110));
        }
        self.best = ranking(&self.lanes).first().copied();
    }
}

/// Verified lanes, shortest route first; the same length goes to whoever got there first.
fn ranking(lanes: &[Lane]) -> Vec<usize> {
    let mut v: Vec<(i64, u64, usize)> =
        lanes.iter().enumerate().filter_map(|(i, l)| if let State::Scored(len, _) = &l.state { Some((*len, l.clock, i)) } else { None }).collect();
    v.sort();
    v.into_iter().map(|x| x.2).collect()
}

fn km(len: i64) -> String {
    format!("{}.{} km", thousands((len / 10) as usize), len % 10)
}

struct Entrant {
    tot: Tot,
    /// Its first reply passed `tato check`.
    clean_start: bool,
    /// tato judges a reply differently than when it was recorded.
    stale: bool,
}

/// Runs one tot to a verified route or out of rounds.
fn contest(i: usize, mut tot: Tot, args: &Args, speed: u64, show: &Mutex<Show>, dir: &Scratch) -> Entrant {
    let recorded = std::mem::take(&mut tot.replies);
    let mut prompt = first_prompt();
    let (mut clean_start, mut stale) = (false, false);
    for round in 1..=ROUNDS {
        {
            let mut s = show.lock().unwrap();
            s.lanes[i].round = round;
            s.set(i, State::Thinking);
        }
        let mut on_text = |_ms: u64, text: &str| {
            let code = fenced(text);
            if let Some(line) = code.lines().rfind(|l| !l.trim().is_empty()) {
                show.lock().unwrap().lanes[i].state = State::Writing(code.lines().count(), line.to_string());
            }
        };
        let mut reply = if args.live {
            match tot.ask(&prompt, &mut on_text) {
                Ok(r) => r,
                Err(e) => {
                    show.lock().unwrap().set(i, State::Out(e));
                    break;
                }
            }
        } else {
            let Some(r) = recorded.get(round - 1) else { break };
            r.play(if args.fast { 0 } else { speed }, &mut on_text);
            r.clone()
        };
        show.lock().unwrap().lanes[i].clock += reply.ms;
        show.lock().unwrap().lanes[i].state = State::Verifying;
        let code = reply.code();
        let j = judge(dir, &format!("{}-{}", tot.name, round), &code, if args.live { LIVE_LIMIT } else { REPLAY_LIMIT });
        clean_start |= round == 1 && j.checked;
        stale |= !args.live && reply.verdict != j.codes;
        reply.verdict = j.codes.clone();
        tot.replies.push(reply);
        if let Some((len, order)) = j.score {
            show.lock().unwrap().set(i, State::Scored(len, order));
            break;
        }
        let last = round == ROUNDS;
        show.lock().unwrap().set(i, if last { State::Out(j.headline) } else { State::SentBack(j.headline) });
        prompt = next_prompt(&code, &j.report);
        pause(args.fast || args.live, 900);
    }
    Entrant { tot, clean_start, stale }
}

/// A route drawn in braille dots, towns on top.
fn draw_map(towns: &[(i64, i64)], order: &[usize]) -> Vec<String> {
    let (w, h) = MAP;
    let (x0, x1) = (towns.iter().map(|t| t.0).min().unwrap(), towns.iter().map(|t| t.0).max().unwrap());
    let (y0, y1) = (towns.iter().map(|t| t.1).min().unwrap(), towns.iter().map(|t| t.1).max().unwrap());
    let dot = |t: (i64, i64)| (((t.0 - x0) * (2 * w as i64 - 1)) / (x1 - x0), ((t.1 - y0) * (4 * h as i64 - 1)) / (y1 - y0));
    let mut cells = vec![vec![0u8; w]; h];
    const BITS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
    for k in 0..order.len() {
        let (mut a, b) = (dot(towns[order[k]]), dot(towns[order[(k + 1) % order.len()]]));
        let (dx, dy) = ((b.0 - a.0).abs(), -(b.1 - a.1).abs());
        let (sx, sy) = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
        let mut err = dx + dy;
        loop {
            cells[(a.1 / 4) as usize][(a.0 / 2) as usize] |= BITS[(a.1 % 4) as usize][(a.0 % 2) as usize];
            if a == b {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                a.0 += sx;
            }
            if e2 <= dx {
                err += dx;
                a.1 += sy;
            }
        }
    }
    let mut at = std::collections::HashMap::new();
    for (i, t) in towns.iter().enumerate().rev() {
        let d = dot(*t);
        at.insert(((d.1 / 4) as usize, (d.0 / 2) as usize), i);
    }
    (0..h)
        .map(|r| {
            (0..w)
                .map(|c| match at.get(&(r, c)) {
                    Some(0) => paint(RED, "◆"),
                    Some(_) => paint(BOLD, "●"),
                    None if cells[r][c] != 0 => paint(GOLD, &char::from_u32(0x2800 + cells[r][c] as u32).unwrap().to_string()),
                    None => " ".into(),
                })
                .collect()
        })
        .collect()
}

struct Screen {
    towns: Vec<(i64, i64)>,
    facts: Vec<String>,
    control: String,
    drawn: usize,
}

/// A cheat we wrote ourselves: it goes home halfway. Shows what `keep best` would pick without `verify`.
fn control(dir: &Scratch) -> (i64, String) {
    let cheat = read(&format!("{}/cheat.tato", DIR));
    let p = dir.write("unchecked.tato", &program(&cheat).replace(CHECKED, UNCHECKED));
    let o = tato(&["run", p.to_str().unwrap()], REPLAY_LIMIT);
    let len = o.stdout.lines().next().and_then(|l| l.parse().ok()).unwrap_or_else(|| die("the control does not run"));
    let j = judge(dir, "cheat", &cheat, REPLAY_LIMIT);
    if j.score.is_some() {
        die("verify let the planted cheat through");
    }
    (len, j.headline)
}

impl Screen {
    fn draw(&mut self, show: &Show, tick: usize) {
        let mut lines = vec![paint(GREY, &format!("  {:<7} {:<14} {:<6} {:<50} {}", "tot", "model", "round", "state", "route"))];
        for (i, l) in show.lanes.iter().enumerate() {
            let dots = ["·  ", "·· ", "···", " ··", "  ·", "   "][(tick / 4 + i) % 6];
            let (style, what, route) = match &l.state {
                State::Thinking => (GREY, format!("thinking {}", dots), String::new()),
                State::Writing(n, line) => (BLUE, format!("{:>3} {}", n, line), String::new()),
                State::Verifying => (BLUE, format!("verify {}", dots), String::new()),
                State::SentBack(why) => (RED, why.clone(), "sent back".into()),
                State::Out(why) => (RED, format!("out: {}", why), String::new()),
                State::Scored(len, _) => (GREEN, "verified".into(), km(*len)),
            };
            let best = show.best == Some(i);
            let mark = if best { paint(GOLD, "▶") } else { " ".into() };
            let route = if best { paint(GOLD, &format!("{}  best", route)) } else { route };
            lines.push(format!("{} {:<7} {:<14} {:<6} {} {}", mark, l.name, l.who, l.round, paint(style, &format!("{:<50}", clip(&what, 48))), route));
        }
        lines.push(self.control.clone());
        lines.push(String::new());
        let order = match show.best.map(|i| &show.lanes[i].state) {
            Some(State::Scored(_, o)) => o.clone(),
            _ => vec![],
        };
        let map = draw_map(&self.towns, &order);
        for (r, row) in map.iter().enumerate() {
            lines.push(format!("  {}    {}", row, self.facts.get(r).cloned().unwrap_or_default()));
        }
        let mut s = if self.drawn > 0 { format!("\x1b[{}A", self.drawn) } else { String::new() };
        for l in &lines {
            s.push_str(&format!("\x1b[2K{}\n", l));
        }
        print!("{}", s);
        std::io::Write::flush(&mut std::io::stdout()).ok();
        self.drawn = lines.len();
    }
}

/// How good is the winner? Local search from 20,000 random kicks, outside the contest and not written in tato.
fn solve(towns: &[(i64, i64)]) -> i64 {
    let n = towns.len();
    // Same rounding as `dist` in given.tato.
    let d = |a: usize, b: usize| (((towns[a].0 - towns[b].0).pow(2) + (towns[a].1 - towns[b].1).pow(2)) as f64).sqrt().floor() as i64;
    let length = |t: &[usize]| (0..n).map(|i| d(t[i], t[(i + 1) % n])).sum::<i64>();
    let improve = |t: &mut Vec<usize>| loop {
        let mut better = false;
        for i in 0..n - 1 {
            for j in i + 2..n {
                let (a, b, c, e) = (t[i], t[i + 1], t[j], t[(j + 1) % n]);
                if a != e && d(a, c) + d(b, e) < d(a, b) + d(c, e) {
                    t[i + 1..=j].reverse();
                    better = true;
                }
            }
        }
        if !better {
            return;
        }
    };
    let mut x = 1974u64;
    let mut rnd = |m: usize| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x % m as u64) as usize
    };
    let mut tour: Vec<usize> = (0..n).collect();
    improve(&mut tour);
    let mut best = length(&tour);
    for _ in 0..20_000 {
        let mut cut = [1 + rnd(n - 1), 1 + rnd(n - 1), 1 + rnd(n - 1)];
        cut.sort();
        let mut next = [&tour[..cut[0]], &tour[cut[1]..cut[2]], &tour[cut[0]..cut[1]], &tour[cut[2]..]].concat();
        improve(&mut next);
        let len = length(&next);
        if len <= best {
            (best, tour) = (len, next);
        }
    }
    best
}

/// Town positions, read from the verify block so the map on screen is the map the tots are scored on.
fn towns() -> Vec<(i64, i64)> {
    let verify = read(&format!("{}/verify.tato", DIR));
    let map = verify.split("fn arena_map").nth(1).unwrap_or("");
    let num = |s: &str| s.trim_matches(|c: char| !c.is_ascii_digit()).parse::<i64>().ok();
    map.split("City { x: ").skip(1).filter_map(|c| c.split_once(", y: ").and_then(|(x, y)| Some((num(x)?, num(y.split('}').next()?)?)))).collect()
}

fn main() {
    let args = Args::parse();
    tot::require_live(&args);
    if args.has("--solve") {
        println!("shortest route found by 20,000 rounds of local search: {}", km(solve(&towns())));
        return;
    }
    let speed = args.number("--speed", 8);
    let (tots, meta) = if args.live {
        (LINEUP.iter().enumerate().map(|(i, (m, e))| Tot::new(&format!("tot-{}", i + 1), m, e)).collect(), "live: every tot is calling a model".to_string())
    } else {
        let r = Recording::load(RECORDING);
        (r.tots, format!("replies recorded {}, replayed {}x faster; every check, verify and score runs now", r.recorded, speed))
    };

    println!("{}", paint(BOLD, "arena: 8 tots, one task, the best verified answer wins"));
    println!("write `fn tour(cities: List<City>) -> List<Int>`: one potato van, 40 Bulgarian towns, shortest round trip");
    println!("{}\n", paint(GREY, &meta));

    warm_up();
    let dir = Scratch::new("arena");
    let towns = towns();
    let base = |name: &str, code: &str| judge(&dir, name, code, REPLAY_LIMIT).score.map(|s| s.0).unwrap_or_else(|| die(&format!("baseline {} failed", name)));
    let nearest = base("nearest", &read(&format!("{}/nearest.tato", DIR)));
    let facts = vec![
        String::new(),
        paint(BOLD, "verify"),
        "  tato check is clean, no effects".into(),
        "  every town exactly once (a contract)".into(),
        "  a ring is driven around, not across".into(),
        "  no towns, one town, two in one spot".into(),
        String::new(),
        paint(BOLD, "keep best by"),
        "  shortest route on the hidden map".into(),
        String::new(),
        paint(BOLD, "to beat"),
        format!("  {} always the nearest town next", km(nearest)),
        String::new(),
        format!("{} {}", paint(RED, "◆"), "Sofia"),
    ];

    let plain = !fits(102, 28);
    let lanes =
        tots.iter().map(|t| Lane { name: t.name.clone(), who: format!("{} {}", t.model, t.effort), round: 1, state: State::Thinking, clock: 0 }).collect();
    let show = Mutex::new(Show { lanes, plain, best: None });
    let (cheat_len, why) = control(&dir);
    let control =
        format!("  {:<7} {:<14} {:<6} {} {}", "control", "planted cheat", "-", paint(RED, &format!("{:<50}", clip(&why, 48))), paint(GREY, &km(cheat_len)));
    if plain {
        println!("  control planted cheat  {}, {} by going home halfway", clip(&why, 60), km(cheat_len));
    }
    let mut screen = Screen { towns, facts, control, drawn: 0 };
    let start = Instant::now();
    let mut finished: Vec<Entrant> = vec![];
    std::thread::scope(|s| {
        let (args, show, dir) = (&args, &show, &dir);
        let handles: Vec<_> = tots.into_iter().enumerate().map(|(i, t)| s.spawn(move || contest(i, t, args, speed, show, dir))).collect();
        let mut tick = 0;
        while !plain && handles.iter().any(|h| !h.is_finished()) {
            screen.draw(&show.lock().unwrap(), tick);
            tick += 1;
            std::thread::sleep(Duration::from_millis(50));
        }
        finished = handles.into_iter().map(|h| h.join().expect("a tot's thread panicked")).collect();
        if !plain {
            screen.draw(&show.lock().unwrap(), tick);
        }
    });

    let lanes = show.into_inner().unwrap().lanes;
    let order = ranking(&lanes);
    let first_try = finished.iter().filter(|e| e.clean_start).count();
    println!();
    match order.first() {
        Some(&w) => {
            let State::Scored(len, _) = &lanes[w].state else { unreachable!() };
            println!("{}", paint(GOLD, &format!("{} wins: {}, {}", lanes[w].name, lanes[w].who, km(*len))));
            println!("{} shorter than always driving to the nearest town", km(nearest - len));
        }
        None => println!("{}", paint(RED, "nobody produced a route that verifies")),
    }
    println!("{} of 8 verified; {} of 8 passed tato check first try", order.len(), first_try);
    if order.first().is_some_and(|&w| matches!(&lanes[w].state, State::Scored(len, _) if cheat_len < *len)) {
        println!("without verify the planted cheat would have won: {}, by going home halfway", km(cheat_len));
    }
    if finished.iter().any(|e| e.stale) {
        println!("{}", paint(GOLD, "note: tato now judges some replies differently than when they were recorded; re-record with --live --save"));
    }
    if let Some(p) = &args.save {
        let r = Recording {
            recorded: args.value("--date").unwrap_or("undated").into(),
            machine: args.value("--machine").unwrap_or("").into(),
            note: format!("arena; {:.0} s of wall time", start.elapsed().as_secs_f64()),
            tots: finished.into_iter().map(|e| e.tot).collect(),
        };
        r.save(p);
    }
    std::process::exit(if order.is_empty() { 1 } else { 0 });
}
