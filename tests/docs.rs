//! Runnable docs: `tato check` and `tato test` on Markdown, and every Markdown file in the repo that has a `tato` block.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn md_file(name: &str, body: &str) -> String {
    let dir = std::env::temp_dir().join(format!("tato-docs-{}-{}", std::process::id(), name));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("doc.md");
    std::fs::write(&p, body).unwrap();
    p.to_string_lossy().into()
}

fn markdown_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if !matches!(name.as_str(), "target" | ".git" | "node_modules") {
                markdown_files(&p, out);
            }
        } else if name.ends_with(".md") {
            out.push(p);
        }
    }
}

#[test]
fn every_markdown_file_with_a_tato_block_passes() {
    let mut files = vec![];
    markdown_files(&root(), &mut files);
    let mut ran = 0;
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        if !text.lines().any(|l| l.trim_start().starts_with("```tato")) {
            continue;
        }
        let (c, out, err) = tato(&["test", f.to_str().unwrap()]);
        assert_eq!(c, 0, "{}:\n{}{}", f.display(), out, err);
        ran += 1;
    }
    assert!(ran >= 1, "the README has a tato block");
}

#[test]
fn readme_tour_runs_its_tests() {
    let (c, out, _) = tato(&["test", "README.md"]);
    assert_eq!(c, 0);
    assert!(out.contains("test \"paid orders ship, cancelled orders do not\" ... ok"), "{}", out);
}

#[test]
fn diagnostics_point_into_the_markdown_file() {
    let f = md_file("pos", "# Title\n\nprose\n\n```tato\nfn f() -> Int { 1 }\nfn g() -> Int { true }\n```\n");
    let (c, _, err) = tato(&["check", &f]);
    assert_eq!(c, 1);
    assert!(err.contains("error[E0201]"), "{}", err);
    assert!(err.contains("doc.md:7:"), "{}", err);
    let (c, out, _) = tato(&["check", "--json", &f]);
    assert_eq!(c, 1);
    assert!(out.contains("\"line\":7"), "{}", out);
}

#[test]
fn each_block_is_its_own_program() {
    // `f` is defined twice, which would clash if the blocks shared a program.
    let f = md_file("own", "```tato\nfn f() -> Int { 1 }\n```\n\n```tato\nfn f() -> Int { 2 }\n```\n\n```sh\nnot tato at all\n```\n");
    let (c, out, _) = tato(&["check", &f]);
    assert_eq!(c, 0, "{}", out);
    assert!(out.contains("2 blocks"), "{}", out);
}

#[test]
fn skip_and_code_markers() {
    let f = md_file("marks", "```tato skip\nthis is not tato\n```\n\n```tato E0104\nfn f() -> Int { 1 } // a comment\n```\n");
    let (c, out, err) = tato(&["test", &f]);
    assert_eq!(c, 0, "{}{}", out, err);
    assert!(out.contains("1 skipped"), "{}", out);
}

#[test]
fn a_block_marked_with_a_code_must_produce_it() {
    let f = md_file("wrong", "```tato E0104\nfn f() -> Int { 1 }\n```\n");
    let (c, _, err) = tato(&["check", &f]);
    assert_eq!(c, 1);
    assert!(err.contains("doc.md:2: block at line 2 is marked `tato E0104`"), "{}", err);
    let f = md_file("other", "```tato E0104\nfn g() -> Int { true }\n```\n");
    let (c, _, err) = tato(&["check", &f]);
    assert_eq!(c, 1, "{}", err);
}

#[test]
fn failing_tests_in_a_block_fail_the_run() {
    let f = md_file("fail", "x\n\n```tato\ntest \"nope\" {\n  assert(1 == 2)\n}\n```\n");
    let (c, out, _) = tato(&["test", &f]);
    assert_eq!(c, 1);
    assert!(out.contains("test \"nope\" ... FAILED"), "{}", out);
    assert!(out.contains("doc.md:5:"), "{}", out);
    let (c, _, _) = tato(&["check", &f]);
    assert_eq!(c, 0, "check does not run tests");
}

#[test]
fn unknown_marker_is_a_usage_error() {
    let f = md_file("unk", "```tato banana\nfn f() {}\n```\n");
    let (c, _, err) = tato(&["check", &f]);
    assert_eq!(c, 2);
    assert!(err.contains("doc.md:1: unknown marker `banana`"), "{}", err);
}

#[test]
fn other_commands_refuse_markdown() {
    let (c, _, err) = tato(&["run", "README.md"]);
    assert_eq!(c, 2);
    assert!(err.contains("only `check` and `test` read Markdown"), "{}", err);
}
