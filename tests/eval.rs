//! `eval` items, `tato eval`, the schema and retries on the way to a host, and `--record` and `--replay`.
//! Nothing here needs a network or a key: hosts are shell one-liners and recorded journals.
#![cfg(unix)]

use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;
use tato::check_source;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().expect("tato was killed"), String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap())
}

const TRIAGE: &str = "examples/triage/triage.tato";
const REPLIES: &str = "examples/triage/replies.ndjson";

fn temp(name: &str, text: &str) -> String {
    let p = std::env::temp_dir().join(format!("tato-eval-{}-{}", std::process::id(), name));
    std::fs::write(&p, text).unwrap();
    p.to_str().unwrap().to_string()
}

fn json(args: &[&str]) -> (i32, Value) {
    let (c, out, err) = tato(args);
    (c, serde_json::from_str(&out).unwrap_or_else(|e| panic!("{}: {}\n{}", e, out, err)))
}

#[test]
fn the_triage_example_replays_offline() {
    let (c, out, err) = tato(&["eval", TRIAGE, "--replay", REPLIES]);
    assert_eq!(c, 0, "{}{}", out, err);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.iter().filter(|l| l.contains(": case ")).count(), 10, "{}", out);
    assert!(lines.last().unwrap().contains("9/10 passed (90%), needs 80%: ok"), "{}", out);
    assert!(out.contains("case 4 FAIL: input") && out.contains("expected Bug, got Account"), "{}", out);
}

#[test]
fn pass_below_the_score_passes_and_above_it_fails() {
    let src = std::fs::read_to_string(root().join(TRIAGE)).unwrap();
    let replies = root().join(REPLIES);
    let with = |name: &str, pass: u32| temp(name, &src.replace("pass: 80,", &format!("pass: {},", pass)));
    let (low, high) = (with("low.tato", 50), with("high.tato", 100));
    let (c, out, _) = tato(&["eval", &low, "--replay", replies.to_str().unwrap()]);
    assert_eq!(c, 0, "{}", out);
    let (c, out, _) = tato(&["eval", &high, "--replay", replies.to_str().unwrap()]);
    assert_eq!(c, 1, "{}", out);
    assert!(out.contains("needs 100%: FAILED"), "{}", out);
    // The score itself is on the line: 90 is enough for 90.
    let (c, _, _) = tato(&["eval", &with("exact.tato", 90), "--replay", replies.to_str().unwrap()]);
    assert_eq!(c, 0);
}

const SMALL: &str = r#"effect model

type Lane = Billing | Bug

/// Pick a lane.
extern fn classify(t: Text) -> Lane uses {model}

eval "lanes" {
  run: classify,
  cases: [("charged twice", Billing)],
  pass: 100,
}
"#;

fn journal(replies: &[&str]) -> String {
    let mut s = String::from("{\"tato_journal\":1}\n");
    for (i, r) in replies.iter().enumerate() {
        s.push_str(&format!("{{\"seq\":{},\"fn\":\"classify\",\"args\":{{\"t\":\"charged twice\"}},\"ok\":{}}}\n", i + 1, r));
    }
    s
}

#[test]
fn a_reply_that_does_not_decode_is_retried() {
    let file = temp("small.tato", SMALL);
    let j = temp("retry.ndjson", &journal(&["\"Refunds\"", "\"Billing\""]));
    let (c, v) = json(&["eval", &file, "--replay", &j, "--json"]);
    assert_eq!(c, 0, "{}", v);
    assert_eq!(v["evals"][0]["cases"][0]["attempts"], 2, "{}", v);
    assert_eq!(v["ok"], true);
}

#[test]
fn replies_that_never_decode_fail_with_the_raw_reply() {
    let file = temp("never.tato", SMALL);
    let j = temp("never.ndjson", &journal(&["\"Refunds\"", "{\"lane\":\"Bug\"}", "42"]));
    let (c, v) = json(&["eval", &file, "--replay", &j, "--json"]);
    assert_eq!(c, 1, "{}", v);
    let case = &v["evals"][0]["cases"][0];
    assert_eq!(case["pass"], false);
    assert_eq!(case["error"]["code"], "E0708", "{}", v);
    let msg = case["error"]["message"].as_str().unwrap();
    assert!(msg.contains("after 3 attempts") && msg.contains("the reply was 42"), "{}", msg);
    assert_eq!(case["attempts"], 3);
    // And as a program: the same diagnostic stops `tato run`.
    let prog = temp("never-run.tato", &SMALL.replace("eval \"lanes\"", "fn main() -> Lane uses {model} { classify(\"charged twice\") }\n\neval \"lanes\""));
    let (c, _, err) = tato(&["run", &prog, "--replay", &j]);
    assert_eq!(c, 1);
    assert!(err.contains("error[E0708]") && err.contains("the reply was 42"), "{}", err);
}

#[test]
fn the_host_gets_the_schema_and_then_the_complaint() {
    let file = temp("host.tato", SMALL);
    let log = temp("requests.log", "");
    // Answers wrongly once, then rightly, and keeps every request it was sent.
    let host = format!(r#"read a; echo "$a" >> {log}; echo '{{"id":1,"ok":"Refunds"}}'; read b; echo "$b" >> {log}; echo '{{"id":2,"ok":"Billing"}}'"#);
    let (c, out, err) = tato(&["eval", &file, "--host", &host]);
    assert_eq!(c, 0, "{}{}", out, err);
    let sent: Vec<Value> = std::fs::read_to_string(&log).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(sent.len(), 2);
    let schema = &sent[0]["returns"];
    assert_eq!(schema["$ref"], "#/$defs/Lane", "{}", sent[0]);
    assert_eq!(schema["$defs"]["Lane"]["enum"], serde_json::json!(["Billing", "Bug"]), "{}", sent[0]);
    assert!(sent[0].get("error").is_none());
    assert_eq!(sent[1]["args"], sent[0]["args"]);
    assert!(sent[1]["error"].as_str().unwrap().contains("Refunds"), "{}", sent[1]);
}

#[test]
fn record_then_replay_gives_the_same_output() {
    let file = temp("rec.tato", SMALL);
    let j = temp("rec.ndjson", "");
    let host = r#"read a; echo '{"id":1,"ok":"Refunds"}'; read b; echo '{"id":2,"ok":"Billing"}'"#;
    let (c, live, err) = tato(&["eval", &file, "--host", host, "--record", &j]);
    assert_eq!(c, 0, "{}{}", live, err);
    let text = std::fs::read_to_string(&j).unwrap();
    let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines[0]["tato_journal"], 1);
    assert_eq!((lines[1]["seq"].as_u64(), lines[2]["seq"].as_u64()), (Some(1), Some(2)), "each attempt is an entry");
    assert!(lines[1].get("error").is_none() && lines[2]["error"].as_str().unwrap().contains("Refunds"));
    let (c, replayed, _) = tato(&["eval", &file, "--replay", &j]);
    assert_eq!(c, 0);
    assert_eq!(live, replayed);
}

#[test]
fn a_journal_that_does_not_fit_is_a_diagnostic() {
    let prog = temp("div.tato", &SMALL.replace("eval \"lanes\"", "fn main() -> Lane uses {model} { classify(\"charged twice\") }\n\neval \"lanes\""));
    let other = temp("div.ndjson", &journal(&["\"Billing\""]).replace("charged twice", "something else"));
    let (c, _, err) = tato(&["run", &prog, "--replay", &other]);
    assert_eq!(c, 1);
    assert!(err.contains("error[E0709]") && err.contains("call 1 of the journal is `classify({\"t\":\"something else\"})`"), "{}", err);
    assert!(err.contains("the program made `classify({\"t\":\"charged twice\"})`"), "{}", err);
    // Past the end.
    let empty = temp("empty.ndjson", "{\"tato_journal\":1}\n");
    let (c, _, err) = tato(&["run", &prog, "--replay", &empty]);
    assert_eq!(c, 1);
    assert!(err.contains("error[E0709]") && err.contains("the journal has 0 entries"), "{}", err);
}

#[test]
fn journal_options_are_checked() {
    let j = temp("opts.ndjson", &journal(&["\"Billing\""]));
    assert_eq!(tato(&["eval", TRIAGE, "--replay", &j, "--record", &j]).0, 2);
    assert_eq!(tato(&["eval", TRIAGE, "--replay", &j, "--host", "true"]).0, 2);
    assert_eq!(tato(&["eval", TRIAGE, "--record", &j]).0, 2);
    assert_eq!(tato(&["eval", TRIAGE, "--replay"]).0, 2);
    let (c, _, err) = tato(&["eval", TRIAGE, "--replay", "no-such-journal.ndjson"]);
    assert_eq!(c, 2);
    assert!(err.contains("cannot read the journal"), "{}", err);
    let bad = temp("bad.ndjson", "{\"tato_journal\":2}\n");
    let (c, _, err) = tato(&["eval", TRIAGE, "--replay", &bad]);
    assert_eq!(c, 2);
    assert!(err.contains("version 2"), "{}", err);
}

#[test]
fn a_file_without_evals_is_a_usage_error() {
    assert_eq!(tato(&["eval", "examples/shop.tato"]).0, 2);
}

#[test]
fn wrong_answers_and_errors_are_told_apart() {
    let file = temp("wrong.tato", SMALL);
    let (c, v) = json(&["eval", &file, "--host", r#"read a; echo '{"id":1,"ok":"Bug"}'"#, "--json"]);
    assert_eq!(c, 1);
    let case = &v["evals"][0]["cases"][0];
    assert_eq!((case["expected"].as_str(), case["actual"].as_str()), (Some("Billing"), Some("Bug")));
    assert!(case.get("error").is_none());
    let (c, v) = json(&["eval", &file, "--host", r#"read a; echo '{"id":1,"err":"rate limited"}'"#, "--json"]);
    assert_eq!(c, 1);
    let e = &v["evals"][0]["cases"][0]["error"];
    assert_eq!(e["code"], "E0707");
    assert!(e["message"].as_str().unwrap().contains("rate limited"));
    // Without a host or journal the extern has nothing to answer it.
    let (c, v) = json(&["eval", &file, "--json"]);
    assert_eq!(c, 1);
    assert_eq!(v["evals"][0]["cases"][0]["error"]["code"], "E0705");
}

#[test]
fn a_rule_keeps_model_calls_out_of_handlers() {
    let src = std::fs::read_to_string(root().join("tests/golden/model_rule.tato")).unwrap();
    let d = check_source(&src).1;
    assert_eq!(d.iter().map(|d| d.code).collect::<Vec<_>>(), ["E0601"]);
    assert!(d[0].message.contains("`handle_ticket` has effect `model` (transitively, via `classify`)"), "{}", d[0].message);
    // The example's own rule holds too: its handler is clean.
    assert!(check_source(&std::fs::read_to_string(root().join(TRIAGE)).unwrap()).1.is_empty());
}

fn codes(src: &str) -> Vec<&'static str> {
    check_source(src).1.iter().map(|d| d.code).collect()
}

#[test]
fn a_bad_eval_is_e0801() {
    let head = "fn twice(n: Int) -> Int { n + n }\nfn pair(a: Int, b: Int) -> Int { a + b }\n";
    let ok = "run: twice, cases: [(1, 2)], pass: 100";
    assert_eq!(codes(&format!("{}eval \"a\" {{ {} }}", head, ok)), Vec::<&str>::new());
    for (what, body) in [
        ("no run", "cases: [(1, 2)], pass: 100"),
        ("no pass", "run: twice, cases: [(1, 2)]"),
        ("no cases", "run: twice, pass: 100"),
        ("empty cases", "run: twice, cases: [], pass: 100"),
        ("unknown run", "run: twic, cases: [(1, 2)], pass: 100"),
        ("two parameters", "run: pair, cases: [(1, 2)], pass: 100"),
        ("pass too big", "run: twice, cases: [(1, 2)], pass: 101"),
        ("pass negative", "run: twice, cases: [(1, 2)], pass: -1"),
        ("pass not a number", "run: twice, cases: [(1, 2)], pass: \"all\""),
        ("repeated", "run: twice, run: twice, cases: [(1, 2)], pass: 100"),
        ("unknown entry", "run: twice, cases: [(1, 2)], pass: 100, mode: 1"),
    ] {
        let src = format!("{}eval \"a\" {{ {} }}", head, body);
        let d = check_source(&src).1;
        assert!(d.iter().any(|d| d.code == "E0801"), "{}: {:?}", what, d.iter().map(|d| d.code).collect::<Vec<_>>());
        assert!(d.iter().all(|d| (1..=3).contains(&d.fixes.len())), "{}", what);
    }
    // Two evals with one name.
    assert_eq!(codes(&format!("{0}eval \"a\" {{ {1} }}\neval \"a\" {{ {1} }}", head, ok)), ["E0801"]);
}

#[test]
fn cases_are_type_checked_against_the_function() {
    let src = "fn twice(n: Int) -> Int { n + n }\neval \"a\" { run: twice, cases: [(\"one\", 2), (1, \"two\")], pass: 100 }";
    assert_eq!(codes(src), ["E0201", "E0201"]);
}

#[test]
fn an_eval_scores_a_plain_function_and_view_lists_it() {
    let src = "fn twice(n: Int) -> Int { n + n }\neval \"doubling\" { run: twice, cases: [(1, 2), (2, 5), (3, 6)], pass: 60 }\n";
    let file = temp("plain.tato", src);
    let (c, out, _) = tato(&["eval", &file]);
    assert_eq!(c, 0, "{}", out);
    assert!(out.contains("case 2 FAIL: input 2, expected 5, got 4") && out.contains("2/3 passed (67%), needs 60%: ok"), "{}", out);
    let (c, out, _) = tato(&["view", &file]);
    assert_eq!(c, 0);
    assert!(out.contains("eval \"doubling\" (run twice)"), "{}", out);
}
