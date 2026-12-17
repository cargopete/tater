//! `env` and `process`: arguments, environment, exit code, running programs.

use std::path::PathBuf;
use std::process::Command;

fn write(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tato-process-{}-{}", std::process::id(), name));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("main.tato");
    std::fs::write(&p, src).unwrap();
    p
}

fn run(src: &str, name: &str, extra: &[&str], envs: &[(&str, &str)]) -> (i32, String, String) {
    let p = write(name, src);
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).arg("run").arg(&p).args(extra).envs(envs.iter().copied()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn codes(src: &str) -> Vec<&'static str> {
    tato::check_source(src).1.iter().map(|d| d.code).collect()
}

#[test]
fn args_reach_the_program() {
    let src = "fn main() -> Unit uses {io, env} { io.print(env.args()) }";
    let (c, out, _) = run(src, "args", &["one", "two words"], &[]);
    assert_eq!((c, out.as_str()), (0, "[\"one\", \"two words\"]\n"));
    // After `--`, words that look like tato flags stay the program's.
    let (_, out, _) = run(src, "dashes", &["--", "--jit", "x"], &[]);
    assert_eq!(out, "[\"--jit\", \"x\"]\n");
    let (_, out, _) = run(src, "none", &[], &[]);
    assert_eq!(out, "[]\n");
}

#[test]
fn env_get_and_allow_list() {
    let src = "fn main() -> Unit uses {io, env} { io.print(env.get(\"TATO_T_A\")); io.print(env.get(\"TATO_T_B\")); io.print(list.len(env.all())) }";
    let envs = [("TATO_T_A", "1"), ("TATO_T_B", "2")];
    let (c, out, _) = run(src, "get", &[], &envs);
    assert_eq!(c, 0);
    assert!(out.starts_with("Some(\"1\")\nSome(\"2\")\n"), "{}", out);
    let (_, out, _) = run(src, "allow", &["--allow-env=TATO_T_A"], &envs);
    assert_eq!(out, "Some(\"1\")\nNone\n1\n");
    let (_, out, _) = run(src, "allow-none", &["--allow-env="], &envs);
    assert_eq!(out, "None\nNone\n0\n");
}

#[test]
fn exit_code_is_the_process_exit_code() {
    let (c, out, _) = run("fn main() -> Unit uses {io, process} { io.print(\"bye\"); process.exit(3) }", "exit", &[], &[]);
    assert_eq!((c, out.as_str()), (3, "bye\n"));
}

#[test]
fn exit_outside_run_is_an_error_not_a_kill() {
    let src = "fn main() -> Unit uses {process} { process.exit(3) }\ntest \"t\" { main() }\n";
    let p = write("exit-test", src);
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).arg("test").arg(&p).output().unwrap();
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stdout).contains("only available under `tato run`"), "{:?}", o);
}

#[test]
fn run_passes_arguments_literally() {
    let src = r#"
fn main() -> Unit uses {io, process} {
    match process.run("echo", ["a; touch pwned", "$(touch pwned)", "`id`", "*"]) {
        Ok(o) => { io.print(o.stdout); io.print(o.code) },
        Err(e) => io.print(e)
    }
}
"#;
    let p = write("literal", src);
    let dir = p.parent().unwrap().to_path_buf();
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).arg("run").arg(&p).current_dir(&dir).output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert_eq!(out, "a; touch pwned $(touch pwned) `id` *\n\n0\n");
    assert!(!dir.join("pwned").exists());
}

#[test]
fn run_reports_stderr_exit_code_and_missing_program() {
    let src = r#"
fn main() -> Unit uses {io, process} {
    match process.run("sh", ["-c", "echo err >&2; exit 7"]) {
        Ok(o) => { io.print(o.stderr); io.print(o.code) },
        Err(e) => io.print(e)
    };
    match process.run("tato-no-such-program", []) {
        Ok(o) => io.print(o.code),
        Err(e) => io.print(e)
    }
}
"#;
    let (c, out, _) = run(src, "stderr", &[], &[]);
    assert_eq!(c, 0);
    assert!(out.starts_with("err\n\n7\ncannot run `tato-no-such-program`"), "{}", out);
}

#[test]
fn effects_are_checked() {
    assert_eq!(codes("fn f() -> Int { process.exit(1) }"), vec!["E0301"]);
    assert_eq!(codes("fn f() -> Unit uses {process} { process.exit(1) }"), Vec::<&str>::new());
    assert_eq!(codes("fn f() -> Result<Output, Text> { process.run(\"ls\", []) }"), vec!["E0301"]);
    assert_eq!(codes("fn f() -> Result<Output, Text> uses {process} { process.run(\"ls\", []) }"), Vec::<&str>::new());
    assert_eq!(codes("fn f() -> List<Text> { env.args() }"), vec!["E0301"]);
    assert_eq!(codes("fn f() -> Option<Text> { env.get(\"HOME\") }"), vec!["E0301"]);
    assert_eq!(codes("fn f() -> Option<Text> uses {env} { env.get(\"HOME\") }"), Vec::<&str>::new());
    // `process` does not imply `env`, and the other way round.
    assert_eq!(codes("fn f() -> Option<Text> uses {process} { env.get(\"HOME\") }"), vec!["E0301"]);
}

#[test]
fn argument_types_are_checked() {
    assert_eq!(codes("fn f() -> Unit uses {process} { process.exit(\"x\") }"), vec!["E0201"]);
    assert_eq!(codes("fn f() -> Result<Output, Text> uses {process} { process.run(\"ls\", \"-l\") }"), vec!["E0201"]);
}
