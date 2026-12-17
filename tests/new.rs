//! `tato new`: what it writes, what it refuses, and whether the project's README tells the truth.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tato-new-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn tato(dir: &Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(dir).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    v.sort();
    v
}

/// The `tato ... # expected output` lines of a Markdown file, in order.
fn documented(markdown: &str) -> Vec<(Vec<String>, String)> {
    let lines = markdown.lines().filter(|l| l.starts_with("tato ") && l.contains(" # "));
    lines
        .map(|l| {
            let (cmd, want) = l.split_once(" # ").unwrap();
            (cmd.split_whitespace().skip(1).map(String::from).collect(), want.trim().to_string())
        })
        .collect()
}

fn assert_documented(dir: &Path, (args, want): &(Vec<String>, String)) {
    let (_, out, err) = tato(dir, &args.iter().map(String::as_str).collect::<Vec<_>>());
    assert!(format!("{out}{err}").contains(want), "README promises {want:?} from tato {args:?}, got:\n{out}{err}");
}

#[test]
fn new_project_runs_and_passes_its_tests() {
    let dir = workdir("runs");
    let (c, out, err) = tato(&dir, &["new", "hello-tot"]);
    assert_eq!((c, err.as_str()), (0, ""));
    assert!(out.contains("cd hello-tot\n  tato run main.tato\n  tato test main.tato\n"), "{out}");
    let project = dir.join("hello-tot");
    assert_eq!(files(&project), [".gitignore", "README.md", "main.tato"]);
    assert_eq!(tato(&project, &["run", "main.tato"]), (0, "hello, world. I am a tot.\nDone\n".into(), "".into()));
    let (c, out, _) = tato(&project, &["test", "main.tato"]);
    assert_eq!(c, 0);
    assert!(out.ends_with("test result: ok. 3 passed; 0 failed\n"), "{out}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn hello_tot_is_the_example_in_the_repo() {
    let dir = workdir("example");
    tato(&dir, &["new", "hello-tot"]);
    for f in [".gitignore", "README.md", "main.tato"] {
        let written = fs::read_to_string(dir.join("hello-tot").join(f)).unwrap();
        assert_eq!(written, fs::read_to_string(root().join("examples/hello-tot").join(f)).unwrap(), "{f}");
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn new_takes_a_path_and_names_the_project_after_its_last_part() {
    let dir = workdir("path");
    let (c, out, _) = tato(&dir, &["new", "demos/картоф_2/"]);
    assert_eq!(c, 0);
    assert!(out.contains("cd demos/картоф_2\n"), "{out}");
    let readme = fs::read_to_string(dir.join("demos/картоф_2/README.md")).unwrap();
    assert!(readme.starts_with("# картоф_2\n"), "{readme}");
    assert!(!readme.contains("hello-tot"), "{readme}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn new_never_touches_what_is_already_there() {
    let dir = workdir("exists");
    fs::create_dir(dir.join("full")).unwrap();
    fs::write(dir.join("full/main.tato"), "mine").unwrap();
    fs::create_dir(dir.join("empty")).unwrap();
    fs::write(dir.join("file"), "mine").unwrap();
    for name in ["full", "empty", "file"] {
        let (c, out, err) = tato(&dir, &["new", name]);
        assert_eq!((c, out.as_str()), (2, ""), "{name}");
        assert!(err.contains(&format!("`{name}` already exists")), "{err}");
    }
    assert_eq!(files(&dir.join("full")), ["main.tato"]);
    assert_eq!(fs::read_to_string(dir.join("full/main.tato")).unwrap(), "mine");
    assert!(files(&dir.join("empty")).is_empty());
    assert_eq!(fs::read_to_string(dir.join("file")).unwrap(), "mine");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn new_rejects_bad_names_and_creates_nothing() {
    let dir = workdir("names");
    for args in [&["new"][..], &["new", "my", "tot"]] {
        let (c, _, err) = tato(&dir, args);
        assert_eq!(c, 2, "{args:?}");
        assert!(err.contains("tato new <name>"), "{args:?}: {err}");
    }
    for name in ["", ".", "..", "sub/..", "-h", ".hidden", "two words", "a\nb"] {
        let (c, _, err) = tato(&dir, &["new", name]);
        assert_eq!(c, 2, "{name:?}");
        assert!(err.contains("is not a project name"), "{name:?}: {err}");
    }
    assert!(files(&dir).is_empty(), "{:?}", files(&dir));
    fs::remove_dir_all(dir).unwrap();
}

/// Follows the scaffolded README from top to bottom, making the edits it asks for.
#[test]
fn project_readme_tells_the_truth() {
    let dir = workdir("readme");
    tato(&dir, &["new", "hello-tot"]);
    let project = dir.join("hello-tot");
    let main = project.join("main.tato");
    let original = fs::read_to_string(&main).unwrap();
    let steps = documented(&fs::read_to_string(project.join("README.md")).unwrap());
    let commands: Vec<&str> = steps.iter().map(|(a, _)| a[0].as_str()).collect();
    assert_eq!(commands, ["run", "test", "view", "check", "fix", "check", "explain"]);

    steps[..3].iter().for_each(|s| assert_documented(&project, s));

    let broken = original.replacen("-> Result<Tot, Text> uses {io} {", "-> Result<Tot, Text> {", 1);
    assert_ne!(broken, original);
    fs::write(&main, broken).unwrap();
    steps[3..5].iter().for_each(|s| assert_documented(&project, s));
    assert_eq!(fs::read_to_string(&main).unwrap(), original, "`tato fix` puts the line back exactly");

    let nudged = original.replacen("  never Done", "  on nudge: Done -> Thinking\n  never Done", 1);
    assert_ne!(nudged, original);
    fs::write(&main, &nudged).unwrap();
    steps[5..].iter().for_each(|s| assert_documented(&project, s));
    tato(&project, &["fix", "main.tato"]);
    assert_eq!(fs::read_to_string(&main).unwrap(), nudged, "`tato fix` leaves the broken `never` alone");
    fs::remove_dir_all(dir).unwrap();
}

/// The README's `tato` commands and its "now break it" transcript. scripts/smoke.sh runs the whole quickstart,
/// install included, on clean machines; this catches drift without one.
#[test]
fn repo_readme_quickstart_tells_the_truth() {
    let readme = fs::read_to_string(root().join("README.md")).unwrap();
    let quickstart = readme.split("\n## ").find(|s| s.starts_with("Quickstart\n")).unwrap();
    let dir = workdir("quickstart");
    tato(&dir, &["new", "hello-tot"]);
    let project = dir.join("hello-tot");
    let steps = documented(quickstart);
    assert_eq!(steps.len(), 2);
    steps.iter().for_each(|s| assert_documented(&project, s));

    let main = project.join("main.tato");
    let original = fs::read_to_string(&main).unwrap();
    fs::write(&main, original.replacen("-> Result<Tot, Text> uses {io} {", "-> Result<Tot, Text> {", 1)).unwrap();
    let (_, _, check) = tato(&project, &["check", "main.tato"]);
    let (_, fix, _) = tato(&project, &["fix", "main.tato"]);
    let transcript = format!("```\n$ tato check main.tato\n{check}\n$ tato fix main.tato\n{fix}```\n");
    assert!(quickstart.contains(&transcript), "the README should show:\n{transcript}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cli_project_runs_and_tests() {
    let dir = workdir("cli");
    assert_eq!(tato(&dir, &["new", "--cli", "filter"]).0, 0);
    let project = dir.join("filter");
    assert_eq!(tato(&project, &["run", "main.tato", "--", "--code=9"]), (9, String::new(), String::new()));
    let (code, out, err) = tato(&project, &["test", "main.tato"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("1 passed"));
    fs::remove_dir_all(dir).unwrap();
}
