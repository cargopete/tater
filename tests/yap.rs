//! `tato yap`: the recorded bakery rant, the output shape, and what happens to replies that do not hold up.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str], stdin: &str) -> (i32, String, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_tato"))
        .args(args)
        .current_dir(root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tato-yap-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn the_bakery_rant_matches_its_golden_output() {
    let (c, out, err) = tato(&["yap", "examples/yap/rant.txt"], "");
    assert_eq!(c, 0, "{err}");
    assert!(err.starts_with("staged:"), "the offline reply must say it is staged: {err}");
    assert_eq!(out, std::fs::read_to_string(root().join("tests/golden/yap_bakery.out")).unwrap());
}

#[test]
fn output_has_concepts_then_files_and_reads_stdin() {
    let rant = std::fs::read_to_string(root().join("examples/yap/rant.txt")).unwrap();
    let (c, out, _) = tato(&["yap"], &rant);
    assert_eq!(c, 0);
    let (head, _) = out.split_once("\n--- file main.tato\n").expect("a file section");
    let concepts: Vec<&str> = head.lines().skip(1).collect();
    assert!(head.starts_with("concepts:\n") && concepts.len() >= 5, "{head}");
    assert!(concepts.iter().all(|l| l.starts_with("  ") && l.contains(": ")), "{head}");
}

#[test]
fn generated_program_passes_check_test_and_run_unedited() {
    let dir = tmp("out");
    let d = dir.to_str().unwrap();
    let (c, _, err) = tato(&["yap", "examples/yap/rant.txt", "--out", d], "");
    assert_eq!(c, 0, "{err}");
    let main = dir.join("main.tato");
    let main = main.to_str().unwrap();
    let (c, out, err) = tato(&["check", main], "");
    assert_eq!((c, out.starts_with("ok:")), (0, true), "{err}");
    let (c, out, _) = tato(&["test", main], "");
    assert_eq!(c, 0);
    assert!(out.contains("test result: ok. 4 passed"), "{out}");
    assert_eq!(tato(&["run", main], "").0, 0);
    let src = std::fs::read_to_string(main).unwrap();
    assert!(src.matches("\nmachine ").count() + src.matches("\nfn ").count() >= 4, "several parts expected");
}

#[test]
fn model_command_gets_the_prompt_and_its_reply_is_checked() {
    let d = tmp("model");
    let reply = root().join("examples/yap/reply.txt");
    // The command reads the prompt (must contain the rant) and answers with the recorded reply.
    let cmd = format!("grep -q 'my own rant' && cat {}", reply.display());
    let (c, out, err) = tato(&["yap", "--model", &cmd], "my own rant about cakes");
    assert_eq!(c, 0, "{err}");
    assert!(!err.contains("staged"), "a live reply is not staged: {err}");
    assert!(out.contains("Volume discount"));
    let (c, _, err) = tato(&["yap", "--model", "false", "--out", d.to_str().unwrap()], "x");
    assert_eq!(c, 1, "{err}");
    assert!(!d.join("main.tato").exists());
}

fn reply_file(name: &str, text: &str) -> String {
    let p = tmp(name).join("reply.txt");
    std::fs::write(&p, text).unwrap();
    p.to_str().unwrap().to_string()
}

#[test]
fn replies_that_do_not_hold_up_are_rejected_and_nothing_is_written() {
    let out = tmp("reject");
    let o = out.to_str().unwrap();
    let cases = [
        ("no concepts", "--- file main.tato\nfn main() -> Unit { () }\n", "no concepts"),
        ("no files", "concept: A | b\n", "no `--- file"),
        ("bad gloss", "concept: A\n--- file main.tato\n", "Name | gloss"),
        ("bad name", "concept: A | b\n--- file ../evil.tato\nfn f() -> Int { 1 }\n", "not a plain"),
        ("type error", "concept: A | b\n--- file main.tato\nfn f() -> Int { \"x\" }\ntest \"t\" { assert(true) }\n", "E0201"),
        ("no tests", "concept: A | b\n--- file main.tato\nfn f() -> Int { 1 }\n", "no `test` blocks"),
        ("failing test", "concept: A | b\n--- file main.tato\nfn f() -> Int { 1 }\ntest \"t\" { assert(f() == 2) }\n", "FAILED"),
    ];
    for (name, text, want) in cases {
        let f = reply_file(&name.replace(' ', "-"), text);
        let (c, stdout, err) = tato(&["yap", "--reply", &f, "--out", o], "a rant");
        assert_eq!(c, 1, "{name}: {err}");
        assert_eq!(stdout, "", "{name}");
        assert!(err.contains(want), "{name}: wanted {want:?} in {err}");
    }
    assert!(std::fs::read_dir(&out).unwrap().next().is_none(), "rejected replies write nothing");
}

#[test]
fn usage_errors_exit_2() {
    for args in [&["yap", "--bogus"][..], &["yap", "--out"], &["yap", "a", "b"], &["yap", "--reply", "x", "--model", "y"], &["yap", "/no/such/rant.txt"]] {
        assert_eq!(tato(args, "").0, 2, "{args:?}");
    }
    assert_eq!(tato(&["yap"], "  \n").0, 2, "an empty rant is a usage error");
}
