use std::process::Command;

fn eval(src: &str, name: &str, replay: bool) -> (i32, Vec<serde_json::Value>) {
    let path = std::env::temp_dir().join(format!("tato-eval-{}-{}.tato", std::process::id(), name));
    std::fs::write(&path, src).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_tato"));
    command.arg("eval").arg(&path).arg("--json");
    if replay {
        command.arg("--replay");
    }
    let out = command.output().unwrap();
    std::fs::remove_file(path).unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    (out.status.code().unwrap(), stdout.lines().map(|line| serde_json::from_str(line).unwrap()).collect())
}

#[test]
fn scores_and_threshold() {
    let src = r#"
fn run(n: Int) -> Int { n }
fn score(input: Int, output: Int) -> Int { output }
eval "accuracy" { cases: [100, 80], run: run, score: score, pass: 90 }
"#;
    let (exit, out) = eval(src, "passing", false);
    assert_eq!(exit, 0, "{out:?}");
    assert_eq!(out[0]["score"], 100);
    assert_eq!(out[1]["score"], 80);
    assert_eq!(out[2]["aggregate"], 90.0);
    let (exit, out) = eval(&src.replace("pass: 90", "pass: 91"), "failing", false);
    assert_eq!(exit, 1);
    assert_eq!(out[2]["ok"], false);
}

#[test]
fn invalid_runtime_score_fails() {
    let src = r#"
fn run(n: Int) -> Int { n }
fn score(input: Int, output: Int) -> Int { 101 }
eval "bad score" { cases: [1], run: run, score: score, pass: 0 }
"#;
    let (exit, out) = eval(src, "range", false);
    assert_eq!(exit, 1);
    assert_eq!(out[0]["diagnostic"]["code"], "E0406");
    assert_eq!(out[1]["ok"], false);
}

#[test]
fn no_evaluations_is_not_success() {
    assert_eq!(eval("fn main() -> Unit { () }", "empty", false).0, 1);
}

#[test]
fn replay_freezes_host_clock() {
    let src = r#"
fn run(n: Int) -> Int uses {time} { time.now() }
fn score(input: Int, output: Int) -> Int { if output == 0 { 100 } else { 0 } }
eval "clock" { cases: [1, 2], run: run, score: score, pass: 100 }
"#;
    let first = eval(src, "replay-first", true);
    assert_eq!(first.0, 0, "{:?}", first.1);
    assert_eq!(first, eval(src, "replay-second", true));
}

#[test]
fn rejects_invalid_definitions() {
    let base = r#"
fn run(n: Int) -> Int { n }
fn score(input: Int, output: Int) -> Int { output }
eval "accuracy" { cases: [100], run: run, score: score, pass: 90 }
"#;
    for (from, to) in [
        ("[100]", "[true]"),
        ("[100]", "[]"),
        ("pass: 90", "pass: 101"),
        ("run: run", "run: missing"),
        ("output: Int", "output: Text"),
        ("pass: 90", "pass: 90, pass: 80"),
        ("-> Int { output }", "-> Int uses {time} { time.now() }"),
        ("-> Int { output }", "-> Int { clock() }"),
    ] {
        let source = format!("{}\nfn clock() -> Int uses {{time}} {{ time.now() }}", base.replace(from, to));
        assert!(!tato::check_source(&source).1.is_empty(), "accepted {to}");
    }
}

#[test]
fn offline_example_runs() {
    let (exit, out) = eval(include_str!("../examples/eval.tato"), "example", true);
    assert_eq!(exit, 0, "{out:?}");
    assert_eq!(out[3]["aggregate"], 100.0);
}
