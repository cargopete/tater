//! `tato trace`, end to end.

use serde_json::Value;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

const ORDER: &str = "examples/events.tato";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn trace(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).arg("trace").args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap(), String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap())
}

fn validate(out: &str) -> Value {
    let schema: Value = serde_json::from_str(&std::fs::read_to_string(root().join("tests/schema/trace.json")).unwrap()).unwrap();
    let v: Value = serde_json::from_str(out).unwrap();
    let validator = jsonschema::validator_for(&schema).unwrap();
    assert!(validator.is_valid(&v), "output does not match the schema: {}", v);
    v
}

#[test]
fn clean_log_exits_0() {
    let (c, out, _) = trace(&[ORDER, "--machine", "Order", "tests/trace/clean.ndjson"]);
    assert_eq!(c, 0, "{}", out);
    assert!(out.contains("2 event(s) replayed") && out.contains("`Shipped`"), "{}", out);
}

#[test]
fn illegal_transition_names_line_state_and_event() {
    let (c, out, _) = trace(&[ORDER, "--machine", "Order", "tests/trace/illegal.ndjson"]);
    assert_eq!(c, 1);
    // Line 2 is blank and line 3 is a bare string, so the offending `pay` is line 4.
    assert!(out.starts_with("illegal.ndjson:4:"), "{}", out);
    assert!(out.contains("`Shipped`") && out.contains("`pay`"), "{}", out);
}

#[test]
fn json_output_matches_schema() {
    let (c, out, _) = trace(&[ORDER, "--machine", "Order", "tests/trace/illegal.ndjson", "--json"]);
    assert_eq!(c, 1);
    let v = validate(&out);
    assert_eq!((v["break"]["line"].as_u64(), v["break"]["state"].as_str(), v["break"]["event"].as_str()), (Some(4), Some("Shipped"), Some("pay")));
    let (c, out, _) = trace(&[ORDER, "--machine", "Order", "tests/trace/clean.ndjson", "--json"]);
    assert_eq!(c, 0);
    let v = validate(&out);
    assert_eq!((v["ok"].as_bool(), v["final"].as_bool(), v["break"].is_null()), (Some(true), Some(true), true));
}

#[test]
fn unreadable_line_is_a_break() {
    let dir = std::env::temp_dir().join(format!("tato-trace-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("bad.ndjson");
    std::fs::write(&log, "{\"event\":\"pay\"}\n{oops\n").unwrap();
    let (c, out, _) = trace(&[ORDER, "--machine", "Order", log.to_str().unwrap(), "--json"]);
    assert_eq!(c, 1);
    let v = validate(&out);
    assert_eq!((v["break"]["kind"].as_str(), v["break"]["line"].as_u64(), v["events"].as_u64()), (Some("bad_line"), Some(2), Some(1)));
    std::fs::write(&log, "{\"kind\":\"pay\"}\n").unwrap();
    let (c, _, _) = trace(&[ORDER, "--machine", "Order", log.to_str().unwrap(), "--field", "kind"]);
    assert_eq!(c, 0);
    let (c, out, _) = trace(&[ORDER, "--machine", "Order", log.to_str().unwrap()]);
    assert_eq!(c, 1, "{}", out);
    assert!(out.contains("no `event` field"), "{}", out);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn usage_errors_exit_2() {
    assert_eq!(trace(&[ORDER, "tests/trace/clean.ndjson"]).0, 2);
    let (c, _, err) = trace(&[ORDER, "--machine", "Nope", "tests/trace/clean.ndjson"]);
    assert_eq!(c, 2);
    assert!(err.contains("machines: Order"), "{}", err);
    assert_eq!(trace(&[ORDER, "--machine", "Order", "tests/trace/missing.ndjson"]).0, 2);
}

#[test]
fn a_million_events_replay() {
    // The order machine ends after two events, so replay a looping one written to a temp dir.
    let dir = std::env::temp_dir().join(format!("tato-trace-big-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (prog, log) = (dir.join("m.tato"), dir.join("big.ndjson"));
    std::fs::write(&prog, "/// A switch.\nmachine Sw {\n  states Off, On, Done\n  initial Off\n  final Done\n  on finish: On -> Done\n  on flip: Off -> On\n  on flip: On -> Off\n}\n").unwrap();
    let mut w = std::io::BufWriter::new(std::fs::File::create(&log).unwrap());
    for i in 0..1_000_000 {
        writeln!(w, "{{\"event\":\"flip\",\"seq\":{}}}", i).unwrap();
    }
    drop(w);
    let (c, out, err) = trace(&[prog.to_str().unwrap(), "--machine", "Sw", log.to_str().unwrap(), "--json"]);
    assert_eq!(c, 0, "{}{}", out, err);
    assert_eq!(validate(&out)["events"], 1_000_000);
    std::fs::remove_dir_all(&dir).unwrap();
}
