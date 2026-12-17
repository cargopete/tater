//! needle: a million lines of tato with three bugs hidden in them. How long until the compiler finds all three?

#[path = "../common/mod.rs"]
mod common;

use common::*;
use std::time::Duration;

/// One generated service: a record, a machine with a `never`, and four functions. `{i}` keeps every name unique.
const UNIT: &str = r#"type Money{i} = { cents: Int, tag: Text }

machine Order{i} {
  states Draft{i}, Paid{i}, Shipped{i}, Void{i}
  initial Draft{i}
  final Shipped{i}, Void{i}
  on pay: Draft{i} -> Paid{i}
  on ship: Paid{i} -> Shipped{i}
  on cancel: Draft{i} -> Void{i}
  on cancel: Paid{i} -> Void{i}
  never Paid{i} ~> Draft{i}
}

/// Total price for a line item, with a bulk discount.
fn price_total_{i}(unit: Money{i}, qty: Int) -> Money{i}
  requires qty > 0
  ensures result.cents <= unit.cents * qty || unit.cents < 0
{
  let cents = unit.cents * qty;
  let off = if cents > {n} { cents / 10 } else { 0 };
  Money{i} { cents: cents - off, tag: unit.tag }
}

fn describe_{i}(o: Order{i}) -> Text {
  match o {
    Draft{i} => "draft",
    Paid{i} => "paid",
    Shipped{i} => "shipped",
    Void{i} => "void"
  }
}

fn charge_{i}(m: Money{i}) -> Result<Unit, Text> uses {net} {
  net.post("https://pay.example/{i}", m.cents)
}

fn checkout_{i}(o: Order{i}, unit: Money{i}, qty: Int) -> Result<Order{i}, Text> uses {net} {
  charge_{i}(price_total_{i}(unit, qty))?;
  Order{i}.pay(o)
}

"#;

/// (what it is, text to find in a unit, what to put there, code that must be reported)
const BUGS: [(&str, &str, &str, &str); 3] = [
    ("a paid order can slip back to draft", "  on cancel: Paid{i} -> Void{i}\n", "  on cancel: Paid{i} -> Void{i}\n  on undo: Paid{i} -> Draft{i}\n", "E0505"),
    ("a checkout reaches the network without saying so", "Result<Order{i}, Text> uses {net}", "Result<Order{i}, Text>", "E0301"),
    ("a match forgets that orders can be void", "    Shipped{i} => \"shipped\",\n    Void{i} => \"void\"\n", "    Shipped{i} => \"shipped\"\n", "E0204"),
];

fn unit(template: &str, i: usize) -> String {
    template.replace("{i}", &i.to_string()).replace("{n}", &(1000 + i % 9000).to_string())
}

struct Haystack {
    src: String,
    /// (code, line, description), in file order.
    planted: Vec<(&'static str, usize, &'static str)>,
}

fn build(lines: usize, seed: u64) -> Haystack {
    let units = lines / UNIT.lines().count() + 1;
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut spots: Vec<usize> = vec![];
    while spots.len() < BUGS.len() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let at = (x % units as u64) as usize;
        if !spots.contains(&at) {
            spots.push(at);
        }
    }
    let (mut src, mut line, mut planted) = (String::new(), 1, vec![]);
    for i in 0..units {
        let text = match spots.iter().position(|s| *s == i) {
            Some(b) => {
                let (what, find, with, code) = BUGS[b];
                let bad = UNIT.replacen(find, with, 1);
                assert_ne!(bad, UNIT, "a bug did not apply");
                planted.push((code, i, what));
                unit(&bad, i)
            }
            None => unit(UNIT, i),
        };
        if let Some(p) = planted.last_mut().filter(|p| p.1 == i) {
            p.1 = line;
        }
        line += text.matches('\n').count();
        src.push_str(&text);
    }
    src.push_str("fn main() -> Unit uses {io} { io.print(\"ok\") }\n");
    Haystack { src, planted }
}

fn main() {
    let args = Args::parse();
    let lines = args.number("--lines", 1_000_000) as usize;
    let seed = args.number("--seed", 1974);
    println!("{}", paint(BOLD, "needle: three bugs in a million lines"));

    warm_up();
    let hay = build(lines, seed);
    let dir = Scratch::new("needle");
    let p = dir.write("big.tato", &hay.src);
    let path = p.to_str().unwrap();
    let total = hay.src.lines().count();
    println!(
        "generated {} lines of tato, {:.1} MB, {} machines",
        thousands(total),
        hay.src.len() as f64 / 1e6,
        thousands(hay.src.matches("\nmachine ").count())
    );
    println!("{}\n", paint(GREY, &format!("hidden at random, seed {}:", seed)));
    for (_, _, what) in &hay.planted {
        println!("  {}", what);
        pause(args.fast, 500);
    }
    pause(args.fast, 1200);

    println!("\n{}", paint(BOLD, "$ tato check big.tato"));
    pause(args.fast, 600);
    let o = tato(&["check", path], Duration::from_secs(600));
    let found = blocks(&o.stderr);
    for b in &found {
        println!();
        // The headline, the place, the line itself and the fix; notes and empty gutters stay in the CLI.
        let keep = |l: &&str| !(l.contains("= see:") || l.contains("= note:") || l.trim_end().ends_with(" |"));
        for (i, l) in b.lines().filter(keep).enumerate() {
            match i {
                0 => wrap(l, 102).iter().for_each(|l| println!("  {}", paint(RED, l))),
                _ if l.contains("= fix") => println!("  {}", paint(GREEN, l)),
                _ => println!("  {}", clip(l, 104)),
            }
        }
        pause(args.fast, 900);
    }
    let secs = o.took.as_secs_f64();
    println!();
    println!("{}", paint(GOLD, &format!("{} lines checked in {:.2} s, one thread, from a cold start", thousands(total), secs)));
    println!(
        "{}",
        paint(
            GREY,
            &format!("{:.2} million lines a second: read, lex, parse, types, effects, machines, rules. No code generation.", total as f64 / secs / 1e6)
        )
    );

    let got: Vec<String> = found.iter().map(|b| headline(b).0).collect();
    let want: Vec<String> = hay.planted.iter().map(|p| p.0.to_string()).collect();
    let near = found.iter().zip(&hay.planted).all(|(b, p)| (p.1..p.1 + UNIT.lines().count() + 1).contains(&headline(b).2));
    if got != want || !near {
        println!("{}", paint(RED, &format!("planted {:?}, but tato reported {:?}", want, got)));
        std::process::exit(1);
    }
    println!("{} planted, {} found, no false alarms", want.len(), got.len());
    pause(args.fast, 1200);

    println!("\n{}", paint(BOLD, "$ tato fix big.tato --grant net"));
    let f = tato(&["fix", path, "--grant", "net"], Duration::from_secs(600));
    println!("  {} in {:.2} s", f.stdout.trim(), f.took.as_secs_f64());
    println!("{}", paint(GREY, "  the network capability is explicitly granted; the other two bugs need a decision"));
    pause(args.fast, 1500);
}
