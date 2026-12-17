//! `tato view --diff`: golden pairs under tests/viewdiff/<case>/ (old.tato, new.tato, expected.txt,
//! expected.json, exit), plus the exit-code contract.

use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn cases() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root().join("tests/viewdiff")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.is_dir()).collect();
    v.sort();
    v
}

#[test]
fn golden_pairs() {
    let all = cases();
    assert!(all.len() >= 20, "one pair per change kind");
    for dir in all {
        let (old, new) = (dir.join("old.tato"), dir.join("new.tato"));
        let (old, new) = (old.to_str().unwrap(), new.to_str().unwrap());
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap();
        let want_exit: i32 = read("exit").trim().parse().unwrap();
        let (c, out, err) = tato(&["view", "--diff", old, new]);
        assert_eq!((c, &out), (want_exit, &read("expected.txt")), "{}: {}", dir.display(), err);
        let (c, out, _) = tato(&["view", "--diff", old, new, "--json"]);
        assert_eq!((c, out), (want_exit, read("expected.json")), "{}", dir.display());
    }
}

fn case(name: &str) -> (String, String) {
    let d = root().join("tests/viewdiff").join(name);
    (d.join("old.tato").to_string_lossy().into(), d.join("new.tato").to_string_lossy().into())
}

#[test]
fn body_only_edit_is_silent() {
    let (o, n) = case("body_only");
    assert_eq!(tato(&["view", "--diff", &o, &n]), (0, String::new(), String::new()));
}

#[test]
fn effect_added_names_the_callers_that_had_to_follow() {
    let (o, n) = case("effect_added_caller");
    let (c, out, _) = tato(&["view", "--diff", &o, &n]);
    assert_eq!(c, 3);
    assert!(out.contains("fn quote: effect added: net") && out.contains("fn report: effect added: net"));
    assert!(!out.contains("untouched"));
}

#[test]
fn never_removed_widens_and_added_does_not() {
    let (o, n) = case("never_removed");
    assert_eq!(tato(&["view", "--diff", &o, &n]).0, 3);
    assert_eq!(tato(&["view", "--diff", &n, &o]).0, 0);
}

#[test]
fn a_file_against_itself_is_empty() {
    let r = "examples/raft/raft.tato";
    assert_eq!(tato(&["view", "--diff", r, r]), (0, String::new(), String::new()));
}

#[test]
fn diagnostics_exit_1_and_usage_exits_2() {
    let (_, n) = case("body_only");
    let (c, _, err) = tato(&["view", "--diff", "tests/golden/type_mismatch.tato", &n]);
    assert_eq!(c, 1);
    assert!(err.contains("E0201"));
    assert_eq!(tato(&["view", "--diff", &n]).0, 2);
    assert_eq!(tato(&["view", "--diff", &n, &n, &n]).0, 2);
}
