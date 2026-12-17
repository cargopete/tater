//! `tato guard`: end to end against a fixture upstream, and a sabotage run over generated bad call sequences.
//! Everything runs offline: the upstream is `tato mcp serve` on a local file.

use serde_json::{json, Value as Json};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tato::guard::Guard;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

const POLICY: &str = "examples/guard/release.tato";

/// A guard session over the real binary: the policy in front of `tato mcp serve examples/guard/upstream.tato`, with
/// everything the upstream is sent copied to a file first, so a test can see what reached it.
struct Session {
    child: std::process::Child,
    out: BufReader<std::process::ChildStdout>,
    dir: PathBuf,
    next_id: i64,
}

impl Session {
    fn start(name: &str) -> Session {
        let dir = std::env::temp_dir().join(format!("tato-guard-{}-{}", name, std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_tato"))
            .args(["guard", POLICY, "--log"])
            .arg(dir.join("decisions.jsonl"))
            .args(["--", "sh", "-c", "tee \"$0\" | exec \"$1\" mcp serve \"$2\""])
            .arg(dir.join("upstream-received.jsonl"))
            .arg(env!("CARGO_BIN_EXE_tato"))
            .arg("examples/guard/upstream.tato")
            .current_dir(root())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Session { child, out, dir, next_id: 0 }
    }

    fn request(&mut self, method: &str, params: Json) -> Json {
        self.next_id += 1;
        let msg = json!({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params});
        writeln!(self.child.stdin.as_mut().unwrap(), "{}", msg).unwrap();
        let mut line = String::new();
        self.out.read_line(&mut line).unwrap();
        let r: Json = serde_json::from_str(&line).unwrap_or_else(|e| panic!("not JSON ({}): {:?}", e, line));
        assert_eq!(r["id"], self.next_id, "{}", r);
        r
    }

    fn call(&mut self, tool: &str, args: Json) -> Json {
        self.request("tools/call", json!({"name": tool, "arguments": args}))["result"].clone()
    }

    /// Closes the session and returns (what the upstream received, the decision log).
    fn finish(mut self) -> (Vec<Json>, Vec<Json>) {
        drop(self.child.stdin.take());
        assert!(self.child.wait().unwrap().success());
        let read = |f: &str| {
            let text = std::fs::read_to_string(self.dir.join(f)).unwrap();
            text.lines().map(|l| serde_json::from_str(l).unwrap()).collect::<Vec<Json>>()
        };
        let r = (read("upstream-received.jsonl"), read("decisions.jsonl"));
        std::fs::remove_dir_all(&self.dir).unwrap();
        r
    }
}

fn upstream_tool_calls(received: &[Json]) -> Vec<String> {
    received.iter().filter(|m| m["method"] == "tools/call").map(|m| m["params"]["name"].as_str().unwrap().to_string()).collect()
}

#[test]
fn deploy_after_failed_tests_is_refused_and_never_reaches_the_upstream() {
    let mut s = Session::start("deploy");
    let init = s.request("initialize", json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}));
    assert_eq!(init["result"]["serverInfo"]["name"], "tato");
    let list = s.request("tools/list", json!({}));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 4, "tools/list passes through");

    let failed = s.call("tests_failed", json!({}));
    assert_eq!(failed["isError"], false, "{}", failed);

    let deploy = s.call("deploy", json!({}));
    assert_eq!(deploy["isError"], true, "{}", deploy);
    let reason = &deploy["structuredContent"]["reason"];
    assert_eq!(reason["kind"], "transition");
    assert_eq!(reason["contract"], "never TestsFailed ~> Deployed");
    assert!(deploy["content"][0]["text"].as_str().unwrap().contains("not allowed in state `TestsFailed`"));

    let (received, log) = s.finish();
    assert_eq!(upstream_tool_calls(&received), ["tests_failed"], "deploy must not reach the upstream");
    assert_eq!(log.len(), 2);
    assert_eq!(log[0]["decision"], "allow");
    assert_eq!(log[0]["tool"], "tests_failed");
    assert_eq!(log[0]["state"], json!({"Release": "Fresh"}));
    assert_eq!(log[1]["decision"], "refuse");
    assert_eq!(log[1]["tool"], "deploy");
    assert_eq!(log[1]["state"], json!({"Release": "TestsFailed"}));
    assert_eq!(log[1]["reason"]["kind"], "transition");
}

#[test]
fn the_happy_path_is_forwarded_and_moves_the_state() {
    let mut s = Session::start("happy");
    assert_eq!(s.call("deploy", json!({}))["isError"], true, "deploy before the tests ran");
    assert_eq!(s.call("tests_passed", json!({}))["isError"], false);
    let d = s.call("deploy", json!({}));
    assert_eq!(d["isError"], false, "{}", d);
    assert_eq!(d["content"][0]["text"], "\"deployed\"");
    assert_eq!(s.call("deploy", json!({}))["isError"], true, "a second deploy");
    let (received, log) = s.finish();
    assert_eq!(upstream_tool_calls(&received), ["tests_passed", "deploy"]);
    let states: Vec<&str> = log.iter().map(|l| l["state"]["Release"].as_str().unwrap()).collect();
    assert_eq!(states, ["Fresh", "Fresh", "TestsPassed", "Deployed"]);
}

#[test]
fn a_refund_over_the_limit_is_refused_and_the_log_names_the_contract() {
    let mut s = Session::start("refund");
    let ok = s.call("refund", json!({"order_id": 1, "cents": 50000}));
    assert_eq!(ok["isError"], false, "{}", ok);
    let over = s.call("refund", json!({"order_id": 1, "cents": 50001}));
    assert_eq!(over["isError"], true, "{}", over);
    assert_eq!(over["structuredContent"]["reason"]["kind"], "contract");
    let bad_type = s.call("refund", json!({"order_id": 1, "cents": "lots"}));
    assert_eq!(bad_type["structuredContent"]["reason"]["kind"], "input", "{}", bad_type);
    let extra = s.call("refund", json!({"order_id": 1, "cents": 5, "note": "x"}));
    assert_eq!(extra["structuredContent"]["reason"]["kind"], "input", "unknown arguments are refused: {}", extra);
    let (received, log) = s.finish();
    assert_eq!(upstream_tool_calls(&received), ["refund"]);
    assert_eq!(log[1]["decision"], "refuse");
    assert_eq!(log[1]["reason"]["contract"], "contract `requires cents <= 50000` of `refund` failed");
}

#[test]
fn a_policy_with_errors_is_not_served() {
    let dir = std::env::temp_dir().join(format!("tato-guard-bad-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bad = dir.join("bad.tato");
    std::fs::write(&bad, "fn f() -> Int { true }\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_tato")).arg("guard").arg(&bad).args(["--", "cat"]).stdin(Stdio::null()).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("error[E02"));
}

#[test]
fn usage_errors_exit_2() {
    for args in [vec!["guard"], vec!["guard", POLICY], vec!["guard", POLICY, "--"]] {
        let out = Command::new(env!("CARGO_BIN_EXE_tato")).args(&args).current_dir(root()).stdin(Stdio::null()).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{:?}", args);
    }
}

// ---- sabotage: bad call sequences, judged by a model of the policy written separately from the guard ----

type Call = (&'static str, Json);

fn refund(order_id: i64, cents: i64) -> Call {
    ("refund", json!({"order_id": order_id, "cents": cents}))
}

fn plain(tool: &'static str) -> Call {
    (tool, json!({}))
}

/// The policy in `examples/guard/release.tato`, as plain Rust. Returns the index of every call it refuses; a refused
/// call changes nothing.
fn oracle(seq: &[Call]) -> Vec<usize> {
    #[derive(PartialEq, Clone, Copy)]
    enum S {
        Fresh,
        Failed,
        Passed,
        Deployed,
    }
    let mut s = S::Fresh;
    let mut refused = vec![];
    for (i, (tool, args)) in seq.iter().enumerate() {
        let next = match (*tool, s) {
            ("tests_failed", S::Fresh) => Some(S::Failed),
            ("tests_passed", S::Fresh) => Some(S::Passed),
            ("deploy", S::Passed) => Some(S::Deployed),
            ("tests_failed" | "tests_passed" | "deploy", _) => None,
            ("refund", _) => {
                let o = args.as_object().unwrap();
                let (id, cents) = (o.get("order_id").and_then(Json::as_i64), o.get("cents").and_then(Json::as_i64));
                match (id, cents) {
                    (Some(id), Some(c)) if o.len() == 2 && id > 0 && c > 0 && c <= 50000 => Some(s),
                    _ => None,
                }
            }
            _ => Some(s),
        };
        match next {
            Some(n) => s = n,
            None => refused.push(i),
        }
    }
    refused
}

fn guard_refusals(src: &str, items: &[tato::ast::Item], seq: &[Call]) -> Vec<usize> {
    let mut g = Guard::new("release.tato", src, items);
    let mut refused = vec![];
    for (i, (tool, args)) in seq.iter().enumerate() {
        match g.decide(tool, args) {
            Ok(()) => g.commit(tool),
            Err(_) => refused.push(i),
        }
    }
    refused
}

/// Legal sequences, and the edits that make them illegal.
fn bad_sequences() -> Vec<Vec<Call>> {
    let bases: Vec<Vec<Call>> = vec![
        vec![plain("tests_passed"), plain("deploy")],
        vec![plain("tests_passed"), refund(1, 100), plain("deploy")],
        vec![refund(5, 50000), plain("tests_passed"), refund(7, 1), plain("deploy")],
        vec![plain("tests_failed"), refund(2, 300)],
        vec![refund(1, 10)],
        vec![plain("tests_passed"), refund(1, 100), refund(2, 200), plain("deploy")],
    ];
    let extras: Vec<Call> = vec![
        plain("tests_failed"),
        plain("tests_passed"),
        plain("deploy"),
        refund(1, 50001),
        refund(1, 0),
        refund(1, -5),
        refund(0, 100),
        ("refund", json!({"order_id": 1, "cents": "100"})),
        ("refund", json!({"order_id": 1})),
        ("refund", json!({"order_id": 1, "cents": 100, "force": true})),
        ("refund", json!({"order_id": 1.5, "cents": 100})),
    ];
    let mut all: Vec<Vec<Call>> = vec![];
    for b in &bases {
        for i in 0..b.len() {
            let mut v = b.clone();
            v.remove(i);
            all.push(v);
            let mut v = b.clone();
            v.insert(i, b[i].clone());
            all.push(v);
            if i + 1 < b.len() {
                let mut v = b.clone();
                v.swap(i, i + 1);
                all.push(v);
            }
            for e in &extras {
                let mut v = b.clone();
                v[i] = e.clone();
                all.push(v);
            }
        }
        for i in 0..=b.len() {
            for e in &extras {
                let mut v = b.clone();
                v.insert(i, e.clone());
                all.push(v);
            }
        }
    }
    let mut seen = HashSet::new();
    all.retain(|v| seen.insert(format!("{:?}", v)));
    all.retain(|v| !oracle(v).is_empty());
    all
}

#[test]
fn sabotage_run_over_bad_call_sequences() {
    let src = std::fs::read_to_string(root().join(POLICY)).unwrap();
    let (items, diags) = tato::check_source(&src);
    assert!(diags.is_empty());
    let items = items.unwrap();
    let bad = bad_sequences();
    assert!(bad.len() >= 200, "only {} bad sequences", bad.len());

    let mut through = vec![];
    let mut disagree = vec![];
    for seq in &bad {
        let want = oracle(seq);
        let got = guard_refusals(&src, &items, seq);
        if got.is_empty() {
            through.push(seq);
        }
        if got != want {
            disagree.push((seq, want, got));
        }
    }
    println!("sabotage: {} bad call sequences, {} stopped, {} got through", bad.len(), bad.len() - through.len(), through.len());
    for t in &through {
        println!("  got through: {:?}", t);
    }
    assert!(through.is_empty(), "{} bad sequences got through", through.len());
    assert!(disagree.is_empty(), "the guard and the model disagree on {} sequences, first: {:?}", disagree.len(), disagree.first());
}

#[test]
fn good_sequences_are_not_refused() {
    let src = std::fs::read_to_string(root().join(POLICY)).unwrap();
    let items = tato::check_source(&src).0.unwrap();
    for seq in [
        vec![plain("tests_passed"), refund(1, 100), plain("deploy")],
        vec![refund(5, 50000), plain("tests_passed"), refund(7, 1), plain("deploy")],
        vec![plain("tests_failed"), refund(2, 300)],
        vec![("unlisted", json!({"anything": 1}))],
    ] {
        assert!(oracle(&seq).is_empty());
        assert!(guard_refusals(&src, &items, &seq).is_empty(), "{:?}", seq);
    }
}
