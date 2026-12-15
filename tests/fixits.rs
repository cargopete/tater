//! Every compile error has a fix, and the fixes work.

mod support;

use std::collections::BTreeMap;
use tato::check_source;
use tato::diag::{Applicability, Diag};
use tato::fix::{fix, once};

#[test]
#[ignore = "measurement over recorded programs: TATO_SAMPLES=file.jsonl cargo test --release --test fixits -- --ignored --nocapture"]
fn rates_on_recorded_programs() {
    let path = std::env::var("TATO_SAMPLES").expect("TATO_SAMPLES");
    let (mut broken, mut in_one, mut in_the_end, mut errors) = (0, 0, 0, 0);
    let mut left: BTreeMap<String, usize> = BTreeMap::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        let r: serde_json::Value = serde_json::from_str(line).unwrap();
        if r["condition"] != "free" || r["finished"] != true {
            continue;
        }
        let src = r["program"].as_str().unwrap();
        let diags = check_source(src).1;
        if diags.is_empty() {
            continue;
        }
        broken += 1;
        errors += diags.len();
        let after = check_source(&once(src, &diags, Applicability::Suggested).0).1;
        in_one += after.is_empty() as usize;
        let show = |d: &Diag| format!("{} {}", d.code, d.message);
        if std::env::var("SHOW").is_ok() && !after.is_empty() {
            println!("==== {} {}\n{}\n---- after one pass\n{}", r["task"], r["seed"], src, once(src, &diags, Applicability::Suggested).0);
            after.iter().for_each(|d| println!("     {}", show(d)));
        }
        let end = check_source(&fix(src, Applicability::Suggested).0).1;
        in_the_end += end.is_empty() as usize;
        end.iter().for_each(|d| *left.entry(show(d)).or_default() += 1);
    }
    println!("{} broken programs, {} errors: {} clean after one pass, {} after `tato fix --suggested`", broken, errors, in_one, in_the_end);
    println!("{:#?}", left);
}
