//! `extern fn`, user-declared effects and the host process that answers them.
#![cfg(unix)]

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use tato::check_source;
use tato::host::Host;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().expect("tato was killed"), String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap())
}

const EXAMPLE: &str = "examples/extern/orders.tato";
const HOST: &str = "python3 examples/extern/host.py";

fn program(name: &str, src: &str) -> String {
    let p = std::env::temp_dir().join(format!("tato-extern-{}-{}.tato", std::process::id(), name));
    std::fs::write(&p, src).unwrap();
    p.to_str().unwrap().to_string()
}

const ONE: &str = r#"effect orders

type Order = { id: Int, total: Int }

/// Fetch one order.
extern fn fetch(id: Int) -> Order uses {orders}

tool total_of(id: Int) -> Int uses {orders} { fetch(id).total }

/// Look an order up.
tool lookup(id: Int) -> Int uses {orders} { total_of(id) }

fn main() -> Int uses {orders} { fetch(7).total }
"#;

fn one(name: &str) -> String {
    program(name, &ONE.replace("tool total_of", "fn total_of"))
}

/// A host that gives `reply` to its first request, whatever it is.
fn says(reply: &str) -> String {
    format!("read line; printf '%s\\n' '{}'", reply)
}

fn codes(src: &str) -> Vec<&'static str> {
    check_source(src).1.iter().map(|d| d.code).collect()
}

#[test]
fn the_example_runs_against_its_python_host() {
    let (c, out, err) = tato(&["run", EXAMPLE, "--host", HOST]);
    assert_eq!((c, err.as_str()), (0, ""));
    assert_eq!(out, "order 1001: ada owes 4200 cents\norder 1002: grace owes 1350 cents\n");
}

#[test]
fn the_example_tests_pass_with_no_host() {
    let (c, out, err) = tato(&["test", EXAMPLE]);
    assert_eq!(c, 0, "{}{}", out, err);
    assert!(out.contains("2 passed; 0 failed"), "{}", out);
}

#[test]
fn check_needs_no_host() {
    assert_eq!(tato(&["check", EXAMPLE]).0, 0);
}

#[test]
fn a_tool_is_called_through_the_host() {
    let p = one("call");
    let host = says(r#"{"id": 1, "ok": {"id": 7, "total": 99}}"#);
    let (c, out, err) = tato(&["call", &p, "lookup", r#"{"id": 7}"#, "--host", &host]);
    assert_eq!((c, out.as_str()), (0, "99\n"), "{}", err);
}

#[test]
fn the_request_is_the_documented_line() {
    let p = one("wire");
    let seen = format!("{}.request", p);
    let host = format!("read line; printf '%s\\n' \"$line\" > '{}'; echo '{{\"id\":1,\"ok\":{{\"id\":7,\"total\":1}}}}'", seen);
    assert_eq!(tato(&["run", &p, "--host", &host]).0, 0);
    let line = std::fs::read_to_string(seen).unwrap();
    let schema = r##""returns":{"$defs":{"Order":{"additionalProperties":false,"properties":{"id":{"type":"integer"},"total":{"type":"integer"}},"required":["id","total"],"type":"object"}},"$ref":"#/$defs/Order"}"##;
    assert_eq!(line, format!("{{\"id\":1,\"fn\":\"fetch\",\"args\":{{\"id\":7}},{}}}\n", schema));
}

#[test]
fn the_host_is_started_once_for_all_calls() {
    let p = program("once", "effect e\n/// Next.\nextern fn next() -> Int uses {e}\nfn main() -> Int uses {e} { next() + next() + next() }\n");
    let host = "n=0; while read line; do n=$((n+1)); echo \"{\\\"id\\\":$n,\\\"ok\\\":$n}\"; done";
    let (c, out, err) = tato(&["run", &p, "--host", host]);
    assert_eq!((c, out.as_str()), (0, "=> 6\n"), "{}", err);
}

#[test]
fn no_host_names_the_extern() {
    let (c, _, err) = tato(&["run", &one("nohost")]);
    assert_eq!(c, 1);
    assert!(err.contains("error[E0705]") && err.contains("`fetch`") && err.contains("--host"), "{}", err);
}

#[test]
fn a_reply_of_the_wrong_type_names_the_path() {
    let host = says(r#"{"id": 1, "ok": {"id": 7, "total": "lots"}}"#);
    let (c, _, err) = tato(&["run", &one("type"), "--host", &host]);
    assert_eq!(c, 1);
    assert!(err.contains("error[E0708]") && err.contains("`$.ok.total`") && err.contains("expected Int"), "{}", err);
    assert!(!err.contains("panicked"), "{}", err);
}

#[test]
fn an_err_reply_carries_the_hosts_words() {
    let host = says(r#"{"id": 1, "err": "database is on fire"}"#);
    let (c, _, err) = tato(&["run", &one("err"), "--host", &host]);
    assert_eq!(c, 1);
    assert!(err.contains("error[E0707]") && err.contains("database is on fire"), "{}", err);
}

#[test]
fn a_host_that_misbehaves_is_a_diagnostic() {
    for (name, host, want) in [
        ("missing", "tato-no-such-host-command", "exited"),
        ("silent-exit", "read line; exit 3", "exited"),
        ("garbage", "read line; echo hello", "not valid JSON"),
        ("wrong-id", r#"read line; echo '{"id": 9, "ok": 1}'"#, "`id`"),
        ("neither", r#"read line; echo '{"id": 1}'"#, "exactly one of `ok` and `err`"),
        ("both", r#"read line; echo '{"id": 1, "ok": 1, "err": "x"}'"#, "exactly one of `ok` and `err`"),
        ("err-not-text", r#"read line; echo '{"id": 1, "err": 5}'"#, "must be a string"),
    ] {
        let (c, _, err) = tato(&["run", &one(name), "--host", host]);
        assert_eq!(c, 1, "{}: {}", name, err);
        assert!(err.contains("error[E0707]") && err.contains(want), "{}: {}", name, err);
        assert!(!err.contains("panicked"), "{}: {}", name, err);
    }
}

#[test]
fn a_host_that_never_answers_times_out() {
    let host = Host::new("exec sleep 30").timeout(Duration::from_millis(300));
    let start = Instant::now();
    let err = host.call("f", &serde_json::json!({})).unwrap_err();
    assert!(err.contains("did not answer"), "{}", err);
    assert!(start.elapsed() < Duration::from_secs(10));
}

/// A host command that leaves a `sleep` running behind its shell, and the file that gets the sleep's pid.
fn with_grandchild(name: &str, then: &str) -> (String, String) {
    let file = program(name, "") + ".pid";
    let _ = std::fs::remove_file(&file);
    (format!("sleep 45 & echo $! > '{0}.tmp'; mv '{0}.tmp' '{0}'; {1}", file, then), file)
}

fn pid_in(file: &str) -> i32 {
    let start = Instant::now();
    loop {
        if let Ok(s) = std::fs::read_to_string(file) {
            return s.trim().parse().unwrap();
        }
        assert!(start.elapsed() < Duration::from_secs(10), "the host never started");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn assert_dies(pid: i32) {
    let start = Instant::now();
    // A killed orphan stays visible until init reaps it, hence the polling.
    while unsafe { libc::kill(pid, 0) } == 0 {
        if start.elapsed() > Duration::from_secs(5) {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            panic!("process {} outlived its host", pid);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_timeout_kills_what_the_host_started() {
    let (command, file) = with_grandchild("orphan-timeout", "wait");
    // Kept alive to the end: it is the timeout that has to kill, not the drop.
    let host = Host::new(command).timeout(Duration::from_secs(1));
    let err = host.call("f", &serde_json::json!({})).unwrap_err();
    assert!(err.contains("did not answer"), "{}", err);
    assert_dies(pid_in(&file));
}

#[test]
fn dropping_the_host_kills_what_it_left_running() {
    let (command, file) = with_grandchild("orphan-drop", r#"read line; echo '{"id": 1, "ok": 1}'"#);
    let host = Host::new(command);
    assert_eq!(host.call("f", &serde_json::json!({})).unwrap(), 1);
    drop(host);
    assert_dies(pid_in(&file));
}

#[test]
fn an_interrupted_tato_takes_the_host_with_it() {
    let (command, file) = with_grandchild("orphan-signal", "wait");
    let mut child = Command::new(env!("CARGO_BIN_EXE_tato")).args(["run", &one("signal"), "--host", &command]).spawn().unwrap();
    let pid = pid_in(&file);
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    child.wait().unwrap();
    assert_dies(pid);
}

#[test]
fn a_failing_host_fails_the_test_and_json_says_how() {
    let p = program("testjson", "effect e\n/// N.\nextern fn n() -> Int uses {e}\ntest \"asks\" { assert(n() == 1) }\n");
    let (c, out, _) = tato(&["test", &p, "--json", "--host", &says(r#"{"id": 1, "ok": true}"#)]);
    assert_eq!(c, 1);
    assert!(out.contains("\"code\":\"E0708\""), "{}", out);
    assert_eq!(tato(&["test", &p, "--host", &says(r#"{"id": 1, "ok": 1}"#)]).0, 0);
}

#[test]
fn using_applies_to_its_own_test_only() {
    let p = program(
        "scoped",
        "effect e\n/// N.\nextern fn n() -> Int uses {e}\nfn one() -> Int { 1 }\ntest \"swapped\" using { n = one } { assert(n() == 1) }\ntest \"not swapped\" { assert(n() == 1) }\n",
    );
    let (c, out, _) = tato(&["test", &p]);
    assert_eq!(c, 1);
    assert!(out.contains("\"swapped\" ... ok") && out.contains("\"not swapped\" ... FAILED") && out.contains("E0705"), "{}", out);
}

#[test]
fn host_needs_a_command() {
    assert_eq!(tato(&["run", EXAMPLE, "--host"]).0, 2);
    assert_eq!(tato(&["check", EXAMPLE, "--host", HOST]).0, 2);
}

#[test]
fn a_user_effect_has_to_be_declared_by_the_caller() {
    let src = "effect orders\n/// F.\nextern fn fetch(id: Int) -> Int uses {orders}\nfn f() -> Int { fetch(1) }\n";
    let d = check_source(src).1;
    assert_eq!(d.iter().map(|d| d.code).collect::<Vec<_>>(), ["E0301"]);
    assert!(d[0].fixes[0].title.contains("`orders`"), "{:?}", d[0].fixes);
}

#[test]
fn a_rule_sees_through_the_extern() {
    let src = std::fs::read_to_string(root().join("tests/golden/extern_rule.tato")).unwrap();
    let d = check_source(&src).1;
    assert_eq!(d.iter().map(|d| d.code).collect::<Vec<_>>(), ["E0601"]);
    assert!(d[0].message.contains("transitively, via `load` -> `fetch_order`"), "{}", d[0].message);
}

#[test]
fn a_rule_can_match_an_extern_itself() {
    let src = "effect orders\n/// F.\nextern fn price_fetch() -> Int uses {orders}\nrule \"pure\": forbid effect orders in \"price_*\"\n";
    let d = check_source(src).1;
    assert_eq!(d.iter().map(|d| d.code).collect::<Vec<_>>(), ["E0601"]);
    assert!(d[0].fixes.iter().all(|f| !f.title.contains("stop declaring")), "{:?}", d[0].fixes);
}

#[test]
fn unknown_effects_list_the_declared_ones() {
    let d = check_source("effect orders\nfn f() -> Int uses {undeclared} { 1 }\n").1;
    assert_eq!(d[0].code, "E0302");
    assert!(d[0].message.contains("`io`, `net`, `time` and `orders`"), "{}", d[0].message);
    assert!(codes("effect model\neffect orders\nfn f() -> Int uses {model, orders} { 1 }\n").is_empty());
}

#[test]
fn an_effect_is_declared_once() {
    assert_eq!(codes("effect orders\neffect orders\n"), ["E0207"]);
    assert_eq!(codes("effect io\n"), ["E0207"]);
}

#[test]
fn an_extern_needs_a_doc_an_effect_and_json_types() {
    assert_eq!(codes("effect e\nextern fn f() -> Int uses {e}\n"), ["E0704"]);
    assert_eq!(codes("/// F.\nextern fn f() -> Int\n"), ["E0303"]);
    assert_eq!(codes("effect e\n/// F.\nextern fn f() -> Option<Option<Int>> uses {e}\n"), ["E0702"]);
}

#[test]
fn a_replacement_has_to_fit() {
    let with = |clause: &str| {
        codes(&format!(
            "effect e\n/// F.\nextern fn f(x: Int) -> Int uses {{e}}\n/// G.\nextern fn g(x: Int) -> Int uses {{e}}\nfn ok(x: Int) -> Int {{ x }}\nfn wordy(x: Int) -> Text {{ \"a\" }}\ntest \"t\" using {{ {} }} {{ assert(true) }}\n",
            clause
        ))
    };
    assert!(with("f = ok").is_empty());
    assert!(with("f = ok, g = ok").is_empty());
    assert_eq!(with("f = wordy"), ["E0304"]);
    assert_eq!(with("f = missing"), ["E0304"]);
    assert_eq!(with("f = g"), ["E0304"]);
    assert_eq!(with("ok = ok"), ["E0304"]);
    assert_eq!(with("f = ok, f = ok"), ["E0304"]);
}

#[test]
fn view_lists_externs_with_their_effects() {
    let (c, out, _) = tato(&["view", EXAMPLE]);
    assert_eq!(c, 0);
    assert!(out.contains("effect orders"), "{}", out);
    assert!(out.contains("extern fn fetch_order(id: Int) -> Order  [uses {orders}]"), "{}", out);
}
