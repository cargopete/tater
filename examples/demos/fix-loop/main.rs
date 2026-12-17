//! fix-loop: a tot repairs broken tato, and the only feedback it gets is what tato prints.

#[path = "../common/mod.rs"]
mod common;

use common::sabotage::{apply_all, mutants, Mutant};
use common::tot::{self, Recording, Tot};
use common::*;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};
use tato::ast::Item;

const MAX_ROUNDS: usize = 8;
const LIMIT: Duration = Duration::from_secs(60);

struct Job {
    name: &'static str,
    intro: String,
    /// What the tot starts from.
    broken: String,
    /// The planted faults and the file before them, when we broke it ourselves.
    planted: Option<(Vec<Mutant>, String)>,
}

fn job(name: &str) -> Job {
    match name {
        "raft" => {
            let file = "examples/raft/raft.tato";
            let src = read(file);
            let faults = plant(&src);
            let broken = apply_all(&src, &faults.iter().collect::<Vec<_>>());
            let intro = format!("{} faults planted in {} ({} lines), picked by seed, not by hand", faults.len(), file, src.lines().count());
            Job { name: "raft", intro, broken, planted: Some((faults, src)) }
        }
        "raft-demo" => {
            let file = "examples/raft/broken_demo.tato";
            Job { name: "raft-demo", intro: format!("{}: five classic Raft bugs", file), broken: read(file), planted: None }
        }
        "nuthatch-demo" => {
            let file = "examples/nuthatch/broken_demo.tato";
            Job { name: "nuthatch-demo", intro: format!("{}: three indexer bugs", file), broken: read(file), planted: None }
        }
        _ => die(&format!("no job `{}`; the jobs are raft, raft-demo and nuthatch-demo", name)),
    }
}

/// The faults in `faults.txt`. The sabotage demo wrote that list: the first eight, in seeded order, that tato can
/// detect, at most one per function.
fn plant(src: &str) -> Vec<Mutant> {
    let items = tato::check_source(src).0.unwrap_or_else(|| die("raft.tato does not parse"));
    let all = mutants(src, &items, "raft_*");
    let wanted: Vec<String> = read("examples/demos/fix-loop/faults.txt").lines().filter(|l| !l.starts_with('#')).map(String::from).collect();
    wanted
        .iter()
        .map(|w| all.iter().find(|m| m.id(src) == *w).cloned().unwrap_or_else(|| die(&format!("raft.tato has changed and this fault no longer fits: {}", w))))
        .collect()
}

/// Everything the tot may not touch, as text.
fn locked(src: &str, whole_fns: bool) -> Option<BTreeSet<String>> {
    let items = tato::parser::parse(src).ok()?;
    let mut pins = BTreeSet::new();
    let text = |s: tato::diag::Span| src[s.start..s.end].to_string();
    for it in &items {
        match it {
            Item::Fn(f) => {
                for c in f.requires.iter() {
                    pins.insert(format!("{} requires {}", f.name, text(c.span)));
                }
                for c in f.ensures.iter() {
                    pins.insert(format!("{} ensures {}", f.name, text(c.span)));
                }
                if whole_fns && !f.name.starts_with("raft_") {
                    pins.insert(format!("fn {} {}", f.name, text(f.body.span)));
                }
            }
            Item::Machine(m) => {
                for n in &m.nevers {
                    pins.insert(format!("{} {}", m.name, text(n.span)));
                }
            }
            Item::Rule(r) => {
                pins.insert(text(r.span));
            }
            Item::Test(t) => {
                pins.insert(text(t.span));
            }
            Item::Type(_) => {}
        }
    }
    Some(pins)
}

struct Gate {
    codes: Vec<String>,
    report: String,
    /// What to show: (command, time, verdict line, details).
    steps: Vec<(String, Duration, bool, String, Vec<String>)>,
}

/// check, then test, then run, stopping at the first that complains. Test and run only exist for whole programs.
fn gate(dir: &Scratch, src: &str) -> Gate {
    let p = dir.write("raft.tato", src);
    let p = p.to_str().unwrap();
    let mut g = Gate { codes: vec![], report: String::new(), steps: vec![] };
    let whole = src.contains("fn main()");
    for cmd in if whole { &["check", "test", "run"][..] } else { &["check"][..] } {
        let checking = Instant::now();
        let diagnostics = if *cmd == "check" { Some(tato::check_source(src).1) } else { None };
        let o = if let Some(d) = &diagnostics {
            Out {
                ok: d.is_empty(),
                stdout: String::new(),
                stderr: d.iter().map(|d| tato::diag::render_human(d, p, src)).collect(),
                took: checking.elapsed(),
                timed_out: false,
            }
        } else {
            tato(&[cmd, p], LIMIT)
        };
        let all = format!("{}\n{}", o.stdout, o.stderr);
        let found = blocks(&all);
        let mut seen = BTreeSet::new();
        let details: Vec<String> = found
            .iter()
            .map(|b| headline(b))
            .filter(|(code, msg, line)| seen.insert((code.clone(), msg.clone(), *line)))
            .map(|(code, msg, line)| format!("{} {:>4}  {}", code, line, msg))
            .collect();
        let verdict = match *cmd {
            _ if o.timed_out => format!("no answer in {} s", LIMIT.as_secs()),
            "check" if o.ok => "clean".into(),
            "check" => format!("{} errors", found.len()),
            "test" => all.lines().rfind(|l| l.starts_with("test result")).unwrap_or("").replace("test result: ", ""),
            _ if o.ok => clip(o.stdout.lines().rev().nth(1).unwrap_or(""), 76),
            _ => "stopped".into(),
        };
        g.steps.push((format!("tato {}", cmd), o.took, o.ok, verdict, details));
        if !o.ok {
            g.codes = match diagnostics {
                Some(d) => d.iter().map(|d| d.code.to_string()).collect(),
                None => found.iter().map(|b| headline(b).0).collect(),
            };
            if o.timed_out {
                g.codes = vec!["timeout".into()];
            }
            let mut uniq = BTreeSet::new();
            let body: Vec<String> = found.into_iter().filter(|b| uniq.insert(b.clone())).collect();
            g.report = format!("$ tato {}\n{}\n", cmd, if body.is_empty() { format!("no answer in {} s", LIMIT.as_secs()) } else { body.join("\n\n") });
            break;
        }
    }
    g
}

/// The edits in a reply that are complete: everything up to the last `>>>>`.
fn edits(reply: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for part in reply.split("<<<<").skip(1) {
        if let Some((find, rest)) = part.split_once("\n====") {
            if let Some((with, _)) = rest.split_once(">>>>") {
                out.push((find.trim_matches('\n').to_string(), with.trim_matches('\n').to_string()));
            }
        }
    }
    out
}

/// Applies one edit. One that does not fit, or that touches the specification, is refused with a reason.
fn apply(src: &str, find: &str, with: &str, pins: &BTreeSet<String>, whole_fns: bool) -> Result<String, String> {
    let n = if find.is_empty() { 0 } else { src.matches(find).count() };
    if n != 1 {
        return Err(format!("this text occurs {} times in the file, not once:\n{}", n, find));
    }
    let next = src.replacen(find, with, 1);
    match locked(&next, whole_fns) {
        Some(now) if !pins.is_subset(&now) => {
            let lost = pins.difference(&now).next().unwrap();
            Err(format!("this edit changes the locked specification ({}):\n{}", clip(lost, 80), find))
        }
        // An edit may leave the file unparseable until the next one; the compiler has the last word.
        _ => Ok(next),
    }
}

/// The function or machine that byte `at` is in.
fn place(src: &str, at: usize) -> String {
    let head = |l: &str| ["fn ", "machine "].iter().any(|k| l.starts_with(k));
    let line = src[..at].lines().chain(src[at..].lines().take(1)).filter(|l| head(l)).last().unwrap_or("");
    line.split(['(', '{', ' ']).nth(1).unwrap_or("").to_string()
}

fn prompt(src: &str, report: &str, refused: &[String]) -> String {
    let mut p =
        format!("{}\n{}\n# The file\n\n```tato\n{}```\n\n# What tato says\n\n{}\n", tot::primer(), read("examples/demos/fix-loop/task.md"), src, report);
    if !refused.is_empty() {
        p.push_str(&format!("\n# Edits of yours that were refused last time\n\n{}\n", refused.join("\n\n")));
    }
    p
}

/// The lines an edit changes, without the context around them.
fn show_edit(place: &str, find: &str, with: &str) {
    let (a, b): (Vec<&str>, Vec<&str>) = (find.lines().collect(), with.lines().collect());
    let same_head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let same_tail = a[same_head..].iter().rev().zip(b[same_head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[same_head..a.len() - same_tail], &b[same_head..b.len() - same_tail]);
    println!("    {}", paint(BOLD, place));
    // One long line for another: start just before the first difference.
    let skip = match (a, b) {
        ([x], [y]) => x.trim().chars().zip(y.trim().chars()).take_while(|(p, q)| p == q).count().saturating_sub(40),
        _ => 0,
    };
    let part = |l: &str| {
        let t: String = l.trim_end().chars().skip(if skip > 0 { l.len() - l.trim_start().len() + skip } else { 0 }).collect();
        clip(&if skip > 0 { format!("…{}", t) } else { t }, 98)
    };
    for l in a {
        println!("    {}", paint(RED, &format!("- {}", part(l))));
    }
    for l in b {
        println!("    {}", paint(GREEN, &format!("+ {}", part(l))));
    }
}

fn show_gate(g: &Gate, fast: bool) {
    for (cmd, took, ok, verdict, details) in &g.steps {
        let mark = if *ok { paint(GREEN, "ok") } else { paint(RED, "no") };
        println!("  {} {:<11} {:>6}  {}", mark, cmd, format!("{} ms", took.as_millis()), if *ok { verdict.clone() } else { paint(RED, verdict) });
        for d in details.iter().take(6) {
            println!("       {}", paint(GOLD, &clip(d, 98)));
            pause(fast, 120);
        }
        if details.len() > 6 {
            println!("       {}", paint(GREY, &format!("and {} more", details.len() - 6)));
        }
        pause(fast, 350);
    }
}

fn main() {
    let args = Args::parse();
    tot::require_live(&args);
    let speed = args.number("--speed", 6);
    let job = job(args.value("--job").unwrap_or("raft"));
    let recording = format!("examples/demos/fix-loop/{}.json", job.name);
    let whole_fns = job.planted.is_some();
    let pins = locked(&job.broken, whole_fns).unwrap_or_else(|| die("the broken file must still parse"));

    let (mut tot, meta) = if args.live {
        (Tot::new("tot", args.value("--model").unwrap_or("haiku"), args.value("--effort").unwrap_or("medium")), String::new())
    } else {
        let mut r = Recording::load(&recording);
        let (run, of) = (args.number("--run", 1) as usize, r.tots.len());
        if run == 0 || run > of {
            die(&format!("--run takes 1 to {} for this job", of));
        }
        let meta = format!("run {} of {} recorded {}, replayed {}x faster; every tato command below runs now", run, of, r.recorded, speed);
        (r.tots.remove(run - 1), meta)
    };
    let recorded = std::mem::take(&mut tot.replies);

    println!("{}", paint(BOLD, "fix-loop: a tot repairs broken tato"));
    println!("{}", job.intro);
    if !meta.is_empty() {
        println!("{}", paint(GREY, &meta));
    }
    if let Some((faults, original)) = &job.planted {
        println!("\n{}", paint(BOLD, "the faults, which the tot is not told"));
        for m in faults {
            println!("  {:<26} {}", format!("{}:{}", m.place, m.line(original)), paint(GREY, m.kind));
            pause(args.fast, 90);
        }
    }
    pause(args.fast, 1500);

    warm_up();
    let dir = Scratch::new("fix-loop");
    let started = Instant::now();
    let mut src = job.broken.clone();
    let mut refused: Vec<String> = vec![];
    let mut thinking_ms = 0;
    let mut stale = false;
    let mut green = false;
    let mut checks = 1;

    println!("\n{}", paint(BOLD, "start"));
    let mut g = gate(&dir, &src);
    show_gate(&g, args.fast);
    let (mechanical, n) = tato::fix_source(&src);
    if n > 0 {
        println!("  {} {:<11} {:>6}  {} repaired by the compiler itself", paint(GREEN, "ok"), "tato fix", "", n);
        src = mechanical;
        g = gate(&dir, &src);
        checks += 1;
        pause(args.fast, 500);
    }

    for round in 1..=MAX_ROUNDS {
        if g.codes.is_empty() {
            green = true;
            break;
        }
        println!("\n{}", paint(BOLD, &format!("round {}", round)));
        let who = format!("{} {}", tot.model, tot.effort);
        let ask = prompt(&src, &g.report, &refused);
        refused.clear();
        let mut seen = 0;
        let clock = |ms: u64, doing: &str| format!("  {} {:<11} {:>6}  {}{}", paint(BLUE, "··"), "tot", format!("{:.1} s", ms as f64 / 1000.0), who, doing);
        // Each edit is shown and applied at the moment the tot finished writing it.
        let mut on_text = |ms: u64, text: &str| {
            let all = edits(text);
            if is_tty() {
                print!("\r\x1b[2K");
            }
            for (find, with) in &all[seen..] {
                let at = src.find(find.as_str()).unwrap_or(0);
                match apply(&src, find, with, &pins, whole_fns) {
                    Ok(next) => {
                        show_edit(&place(&src, at), find, with);
                        src = next;
                    }
                    Err(why) => {
                        println!("    {}", paint(GOLD, &format!("refused: {}", clip(&why, 90))));
                        refused.push(why);
                    }
                }
            }
            seen = all.len();
            if is_tty() {
                print!("{}", clock(ms, if text.is_empty() { ", thinking" } else { ", writing edits" }));
                std::io::Write::flush(&mut std::io::stdout()).ok();
            }
        };
        let mut reply = if args.live {
            tot.ask(&ask, &mut on_text).unwrap_or_else(|e| die(&e))
        } else {
            let Some(r) = recorded.get(round - 1) else { break };
            stale |= r.verdict != g.codes;
            r.play(if args.fast { 0 } else { speed }, &mut on_text);
            r.clone()
        };
        println!("{}{}", if is_tty() { "\r\x1b[2K" } else { "" }, clock(reply.ms, ""));
        reply.verdict = g.codes.clone();
        thinking_ms += reply.ms;
        tot.replies.push(reply);
        g = gate(&dir, &src);
        checks += 1;
        show_gate(&g, args.fast);
        green = g.codes.is_empty();
        if green {
            break;
        }
    }

    println!();
    let rounds = tot.replies.len();
    println!("{}: {} check iterations, {} model rounds, {:.3} s wall time", job.name, checks, rounds, started.elapsed().as_secs_f64());
    let tokens: u64 = tot.replies.iter().filter_map(|r| r.out_tokens).sum();
    if green {
        println!("{}", paint(GREEN, &format!("green after {} round{}", rounds, if rounds == 1 { "" } else { "s" })));
    } else {
        println!("{}", paint(RED, &format!("still broken after {} rounds", rounds)));
    }
    if let Some((faults, original)) = &job.planted {
        let rewritten: Vec<&str> = faults.iter().filter(|m| !repaired(m, original, &src)).map(|m| m.place.as_str()).collect();
        println!("{} of {} functions read exactly as they did before we broke them", faults.len() - rewritten.len(), faults.len());
        if green && !rewritten.is_empty() {
            println!("rewritten by the tot, and passing: {}", rewritten.join(", "));
        }
        let trace = |text: &str| tato(&["run", dir.write("trace.tato", text).to_str().unwrap()], LIMIT).stdout;
        let (before, after) = (trace(original), trace(&src));
        let same = if before == after { "identical to" } else { "DIFFERENT from" };
        println!("the simulation's {}-line trace is {} the original's", before.lines().count(), same);
    }
    let kept = locked(&src, whole_fns).is_some_and(|now| pins.is_subset(&now));
    println!("specification {}: {} locked items", if kept { "untouched" } else { "CHANGED" }, pins.len());
    println!("{}", paint(GREY, &format!("the tot took {:.1} s and wrote {} tokens", thinking_ms as f64 / 1000.0, thousands(tokens as usize))));
    if stale {
        println!("{}", paint(GOLD, "note: tato now reports different codes than when this was recorded; re-record with --live --save"));
    }
    if let Some(p) = &args.save {
        let r = Recording {
            recorded: args.value("--date").unwrap_or("undated").into(),
            machine: args.value("--machine").unwrap_or("").into(),
            note: format!("fix-loop --job {}; {:.0} s of wall time", job.name, started.elapsed().as_secs_f64()),
            tots: vec![Tot { name: "run 1".into(), ..tot }],
        };
        r.save(p);
    }
    std::process::exit(if green && kept { 0 } else { 1 });
}

/// The function or machine a fault was planted in reads exactly as it did before.
fn repaired(m: &Mutant, original: &str, now: &str) -> bool {
    let body = |src: &str| {
        let items = tato::parser::parse(src).ok()?;
        items.iter().find_map(|it| match it {
            Item::Fn(f) if f.name == m.place => Some(src[f.body.span.start..f.body.span.end].to_string()),
            Item::Machine(k) if format!("machine {}", k.name) == m.place => {
                Some(k.trans.iter().map(|t| &src[t.span.start..t.span.end]).collect::<Vec<_>>().join("\n"))
            }
            _ => None,
        })
    };
    body(original).is_some() && body(original) == body(now)
}
