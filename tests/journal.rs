//! `--record` and `--replay`: the journal at the effect boundary (docs/journal.md).

use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

/// A scratch directory of our own, so tests do not meet each other's files.
fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tato-journal-{}-{}", std::process::id(), name));
    std::fs::create_dir_all(&d).unwrap();
    d
}

const PROGRAM: &str = "tests/journal/time_and_post.tato";

#[test]
fn replay_of_orders_is_byte_identical() {
    let j = scratch("orders").join("j.ndjson");
    let j = j.to_str().unwrap();
    let args = r#"{"order_id": 1001, "note": "called back"}"#;
    let rec = tato(&["call", "examples/tools/orders.tato", "add_note", args, "--record", j]);
    assert_eq!(rec.0, 0, "{}", rec.2);
    assert!(rec.2.contains("net.post stub"), "{}", rec.2);
    let journal = std::fs::read_to_string(j).unwrap();
    assert_eq!(journal.lines().count(), 2, "{}", journal);
    let rep = tato(&["call", "examples/tools/orders.tato", "add_note", args, "--replay", j]);
    assert_eq!(rep, rec);
}

#[test]
fn replayed_clock_is_the_recorded_one() {
    let dir = scratch("clock");
    let j = dir.join("j.ndjson");
    let rec = tato(&["run", PROGRAM, "--record", j.to_str().unwrap()]);
    assert_eq!(rec.0, 0, "{}", rec.2);
    let rep = tato(&["run", PROGRAM, "--replay", j.to_str().unwrap()]);
    assert_eq!(rep, rec);
    // A journal that says another time makes the program print that time.
    let text = std::fs::read_to_string(&j).unwrap();
    let edited: Vec<String> = text
        .lines()
        .map(|l| if l.contains("time.now") { l.replace(&l[l.find("\"result\":").unwrap() + 9..l.find(",\"seq\"").unwrap()], "42") } else { l.to_string() })
        .collect();
    std::fs::write(&j, edited.join("\n") + "\n").unwrap();
    let (c, out, _) = tato(&["run", PROGRAM, "--replay", j.to_str().unwrap()]);
    assert_eq!(c, 0);
    assert_eq!(out.lines().next(), Some("42"));
}

#[test]
fn a_changed_argument_is_a_mismatch() {
    let dir = scratch("changed");
    let j = dir.join("j.ndjson");
    let j = j.to_str().unwrap();
    assert_eq!(tato(&["run", PROGRAM, "--record", j]).0, 0);
    let edited = dir.join("edited.tato");
    std::fs::write(&edited, std::fs::read_to_string(root().join(PROGRAM)).unwrap().replace("\"hello\"", "\"bye\"")).unwrap();
    let (c, _, err) = tato(&["run", edited.to_str().unwrap(), "--replay", j]);
    assert_eq!(c, 1);
    assert!(err.contains("E0408"), "{}", err);
    assert!(err.contains("seq 1"), "{}", err);
    assert!(err.contains(r#"recorded: net.post("https://hooks.example/a", "hello")"#), "{}", err);
    assert!(err.contains(r#"attempted: net.post("https://hooks.example/a", "bye")"#), "{}", err);
}

#[test]
fn a_truncated_journal_stops_at_the_first_missing_entry() {
    let dir = scratch("cut");
    let j = dir.join("j.ndjson");
    assert_eq!(tato(&["run", PROGRAM, "--record", j.to_str().unwrap()]).0, 0);
    let text = std::fs::read_to_string(&j).unwrap();
    let cut = dir.join("cut.ndjson");
    std::fs::write(&cut, text.lines().take(2).collect::<Vec<_>>().join("\n") + "\n").unwrap();
    let (c, _, err) = tato(&["run", PROGRAM, "--replay", cut.to_str().unwrap()]);
    assert_eq!(c, 1);
    assert!(err.contains("E0408") && err.contains("seq 1") && err.contains("recorded: nothing"), "{}", err);
    assert!(err.contains("attempted: net.post("), "{}", err);
}

#[test]
fn record_and_replay_together_are_a_usage_error() {
    let (c, _, err) = tato(&["run", PROGRAM, "--record", "a.ndjson", "--replay", "b.ndjson"]);
    assert_eq!(c, 2);
    assert!(err.contains("cannot be used together"), "{}", err);
    assert_eq!(tato(&["run", PROGRAM, "--record"]).0, 2);
    assert_eq!(tato(&["check", PROGRAM, "--record", "a.ndjson"]).0, 2);
}

#[test]
fn bad_journals_are_usage_errors() {
    let dir = scratch("bad");
    let p = dir.join("bad.ndjson");
    for text in ["", "not json\n", "{\"tato_journal\":2}\n", "{\"tato_journal\":1}\n{\"seq\":3}\n"] {
        std::fs::write(&p, text).unwrap();
        assert_eq!(tato(&["run", PROGRAM, "--replay", p.to_str().unwrap()]).0, 2, "{:?}", text);
    }
    assert_eq!(tato(&["run", PROGRAM, "--replay", dir.join("missing").to_str().unwrap()]).0, 2);
}

#[test]
fn tests_share_one_journal() {
    let dir = scratch("tests");
    let j = dir.join("j.ndjson");
    let j = j.to_str().unwrap();
    let rec = tato(&["test", PROGRAM, "--record", j]);
    assert_eq!(rec.0, 0, "{}", rec.1);
    assert_eq!(std::fs::read_to_string(j).unwrap().lines().count(), 2);
    assert_eq!(tato(&["test", PROGRAM, "--replay", j]), rec);
}

/// The example in docs/journal.md is a journal this tato reads, and it matches the schema.
#[test]
fn documented_example_validates() {
    let doc = std::fs::read_to_string(root().join("docs/journal.md")).unwrap();
    let block = doc.split("```ndjson\n").nth(1).and_then(|r| r.split("```").next()).expect("an ndjson block in docs/journal.md");
    let schema: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root().join("docs/journal.schema.json")).unwrap()).unwrap();
    let v = jsonschema::validator_for(&schema).expect("a valid JSON Schema");
    assert_eq!(block.lines().count(), 3);
    for line in block.lines() {
        let j: serde_json::Value = serde_json::from_str(line).unwrap();
        assert!(v.is_valid(&j), "{}", line);
    }
    assert!(tato::journal::Journal::replay_from(block).is_ok());
    // And the schema rejects what is not a line.
    assert!(!v.is_valid(&serde_json::json!({"seq": 0, "call": "io.print", "args": [], "result": null})));
    // What `--record` writes validates too.
    let j = scratch("schema").join("j.ndjson");
    assert_eq!(tato(&["run", PROGRAM, "--record", j.to_str().unwrap()]).0, 0);
    for line in std::fs::read_to_string(&j).unwrap().lines() {
        assert!(v.is_valid(&serde_json::from_str::<serde_json::Value>(line).unwrap()), "{}", line);
    }
}
