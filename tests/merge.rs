//! `tato merge`: three-way merge by item, and as a git merge driver in a temporary repo.

use std::path::{Path, PathBuf};
use std::process::Command;

const BASE: &str = "type Money = { cents: Int }

/// Double a number.
fn double(n: Int) -> Int { n * 2 }

fn helper(n: Int) -> Int { n + 1 }

fn main() -> Int { double(helper(1)) }
";

fn tato() -> Command {
    Command::new(env!("CARGO_BIN_EXE_tato"))
}

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tato-merge-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Run `tato merge` on three sources; returns exit code, the merged file and stderr.
fn run(name: &str, base: &str, ours: &str, theirs: &str) -> (i32, String, String) {
    let d = tmp(name);
    for (n, s) in [("base", base), ("ours", ours), ("theirs", theirs)] {
        std::fs::write(d.join(format!("{}.tato", n)), s).unwrap();
    }
    let o = tato().current_dir(&d).args(["merge", "base.tato", "ours.tato", "theirs.tato"]).output().unwrap();
    (o.status.code().unwrap(), std::fs::read_to_string(d.join("ours.tato")).unwrap(), String::from_utf8_lossy(&o.stderr).into())
}

#[test]
fn two_appended_functions_merge_clean() {
    let ours = format!("{}\nfn triple(n: Int) -> Int {{ n * 3 }}\n", BASE);
    let theirs = format!("{}\nfn quad(n: Int) -> Int {{ n * 4 }}\n", BASE);
    let (code, merged, err) = run("append", BASE, &ours, &theirs);
    assert_eq!(code, 0, "{}", err);
    assert!(merged.contains("fn triple") && merged.contains("fn quad") && merged.contains("fn main"));
    assert!(!merged.contains("<<<<<<<"));
    let p = tmp("append-check").join("m.tato");
    std::fs::write(&p, &merged).unwrap();
    let c = tato().args(["check", p.to_str().unwrap()]).output().unwrap().status.code().unwrap();
    assert_eq!(c, 0);
}

#[test]
fn edits_to_different_functions_merge_clean() {
    let ours = BASE.replace("n * 2", "n + n");
    let theirs = BASE.replace("n + 1", "n + 10");
    let (code, merged, err) = run("different", BASE, &ours, &theirs);
    assert_eq!(code, 0, "{}", err);
    assert!(merged.contains("n + n") && merged.contains("n + 10"));
    assert!(merged.contains("/// Double a number."));
}

#[test]
fn one_function_changed_on_both_sides_conflicts_on_that_function_only() {
    let ours = BASE.replace("n * 2", "n + n");
    let theirs = BASE.replace("n * 2", "2 * n").replace("n + 1", "n + 10");
    let (code, merged, err) = run("conflict", BASE, &ours, &theirs);
    assert_eq!(code, 1);
    assert!(err.contains("fn `double`"), "{}", err);
    let start = merged.find("<<<<<<< ours").unwrap();
    let end = merged.find(">>>>>>> theirs").unwrap();
    let block = &merged[start..end];
    assert!(block.contains("fn double(n: Int) -> Int { n + n }"));
    assert!(block.contains("fn double(n: Int) -> Int { 2 * n }"));
    assert!(!block.contains("fn main") && !block.contains("type Money"));
    assert_eq!(merged.matches("<<<<<<<").count(), 1);
    // Theirs' change to the other function came through.
    assert!(merged.contains("n + 10"));
}

#[test]
fn rename_on_one_side_and_a_call_to_the_old_name_on_the_other_is_refused() {
    let ours = BASE.replace("helper", "assist");
    let theirs = format!("{}\nfn caller() -> Int {{ helper(5) }}\n", BASE);
    let (code, merged, err) = run("rename", BASE, &ours, &theirs);
    assert_eq!(code, 1);
    assert!(err.contains("merge refused"), "{}", err);
    assert!(err.contains("helper"), "{}", err);
    assert!(merged.contains("fn assist") && merged.contains("fn caller"));
}

#[test]
fn deleting_on_one_side_and_leaving_alone_on_the_other_deletes() {
    let ours = BASE.replace("fn helper(n: Int) -> Int { n + 1 }\n\n", "").replace("helper(1)", "1");
    let (code, merged, err) = run("delete", BASE, &ours, BASE);
    assert_eq!(code, 0, "{}", err);
    assert!(!merged.contains("fn helper"));
}

#[test]
fn a_side_that_does_not_parse_is_a_usage_error() {
    let (code, _, err) = run("broken", BASE, "fn (", BASE);
    assert_eq!(code, 2);
    assert!(err.contains("ours"), "{}", err);
}

fn git(dir: &Path, args: &[&str]) -> (bool, String) {
    let o = Command::new("git").current_dir(dir).args(args).env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_SYSTEM", "/dev/null").output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr))
}

#[test]
fn runs_as_a_git_merge_driver() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let d = tmp("driver");
    let g = |args: &[&str]| {
        let (ok, out) = git(&d, args);
        assert!(ok, "git {:?}: {}", args, out);
    };
    g(&["init", "-q", "-b", "main"]);
    g(&["config", "user.email", "t@example.com"]);
    g(&["config", "user.name", "t"]);
    g(&["config", "merge.tato.name", "merge by item"]);
    g(&["config", "merge.tato.driver", &format!("{} merge %O %A %B", env!("CARGO_BIN_EXE_tato"))]);
    std::fs::write(d.join(".gitattributes"), "*.tato merge=tato\n").unwrap();
    std::fs::write(d.join("a.tato"), BASE).unwrap();
    g(&["add", "."]);
    g(&["commit", "-q", "-m", "base"]);
    g(&["checkout", "-q", "-b", "theirs"]);
    std::fs::write(d.join("a.tato"), format!("{}\nfn quad(n: Int) -> Int {{ n * 4 }}\n", BASE)).unwrap();
    g(&["commit", "-q", "-am", "quad"]);
    g(&["checkout", "-q", "main"]);
    std::fs::write(d.join("a.tato"), format!("{}\nfn triple(n: Int) -> Int {{ n * 3 }}\n", BASE)).unwrap();
    g(&["commit", "-q", "-am", "triple"]);

    // Plain line merge would conflict on the two appended functions; the driver does not.
    g(&["merge", "-q", "--no-edit", "theirs"]);
    let merged = std::fs::read_to_string(d.join("a.tato")).unwrap();
    assert!(merged.contains("fn triple") && merged.contains("fn quad") && !merged.contains("<<<<<<<"));

    // Same function edited on both sides: git reports a conflict, holding only that function.
    g(&["checkout", "-q", "-b", "left", "HEAD~1"]);
    std::fs::write(d.join("a.tato"), BASE.replace("n * 2", "n + n")).unwrap();
    g(&["commit", "-q", "-am", "left"]);
    g(&["checkout", "-q", "-b", "right", "HEAD~1"]);
    std::fs::write(d.join("a.tato"), BASE.replace("n * 2", "2 * n")).unwrap();
    g(&["commit", "-q", "-am", "right"]);
    let (ok, _) = git(&d, &["merge", "-q", "--no-edit", "left"]);
    assert!(!ok);
    let merged = std::fs::read_to_string(d.join("a.tato")).unwrap();
    assert_eq!(merged.matches("<<<<<<<").count(), 1);
    assert!(merged.contains("fn double(n: Int) -> Int { n + n }") && merged.contains("fn double(n: Int) -> Int { 2 * n }"));
}
