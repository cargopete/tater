//! Package fixtures use a real local Git remote and never require the network.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn fixture(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("target/packages-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn package(dir: &Path, name: &str, effects: &str, deps: &str, src: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("tato.toml"), format!("[package]\nname='{name}'\nversion='1.0'\nentry='main.tato'\neffects=[{effects}]\n[dependencies]\n{deps}\n"))
        .unwrap();
    fs::write(dir.join("main.tato"), src).unwrap();
}

fn tato(dir: &Path, cmd: &str, ok: bool) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_tato")).arg(cmd).current_dir(dir).output().unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.status.success(), ok, "{cmd}: {text}");
    text
}

#[test]
fn offline_from_lock_and_reviewed_updates() {
    let dir = fixture("offline");
    let remote = dir.join("remote");
    package(&remote, "two", "", "", "fn two() -> Int { 2 }");
    let git = |args: &[&str]| {
        let out = Command::new("git").current_dir(&remote).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "--template="]);
    git(&["add", "main.tato", "tato.toml"]);
    git(&["-c", "user.name=fixture", "-c", "user.email=test@example.org", "-c", "commit.gpgsign=false", "commit", "-m", "fixture"]);
    let rev = git(&["rev-parse", "HEAD"]);
    let deps = format!("one={{path='one'}}\ntwo={{git='./remote', rev='{rev}'}}");
    package(&dir, "app", "", &deps, "test \"linked\" { assert(one() + two() == 3) }");
    package(&dir.join("one"), "one", "", "", "fn one() -> Int { 1 }");
    assert!(tato(&dir, "build", false).contains("one"));
    tato(&dir, "lock", true);
    fs::remove_dir_all(remote).unwrap();
    assert!(!dir.join("target").exists());
    tato(&dir, "build", true);
    assert!(tato(&dir, "test", true).contains("1 passed"));
    let file = dir.join("tato.lock");
    let lock = fs::read_to_string(&file).unwrap();
    fs::write(&file, lock.replace("{ 2 }", "{ 4 }")).unwrap();
    assert!(tato(&dir, "build", false).contains("two"));
    fs::write(&file, &lock).unwrap();
    fs::write(dir.join("one/main.tato"), "fn one() -> Int { 7 }").unwrap();
    assert!(tato(&dir, "test", false).contains("one: content"));
    assert_eq!(fs::read_to_string(file).unwrap(), lock);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn root_effect_ceiling_reports_the_chain() {
    let dir = fixture("effects");
    let src = "fn send() -> Result<Unit, Text> uses {net} { deliver() }";
    let deps = "wire={path='lib'}";
    package(&dir, "app", "", deps, src);
    package(&dir.join("lib"), "wire", "'net'", "", "fn deliver() -> Result<Unit, Text> uses {net} { net.post(\"url\", 1) }");
    tato(&dir, "lock", true);
    let error = tato(&dir, "check", false);
    assert!(error.contains("app.send") && error.contains("`deliver` -> `net.post`"), "{error}");
    package(&dir, "app", "'net'", deps, src);
    tato(&dir, "build", true);
    package(&dir.join("lib"), "wire", "", "", "test \"network\" { assert(is_ok(net.post(\"url\", 1))) }");
    package(&dir, "app", "'net'", deps, "");
    tato(&dir, "lock", true);
    assert!(tato(&dir, "test", false).contains("wire.network"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shared_transitive_path_is_linked_once_and_cycles_fail() {
    let dir = fixture("diamond");
    package(&dir, "app", "", "a={path='a'}\nb={path='b'}", "test \"shared\" { assert(answer() == 42) }");
    package(&dir.join("a"), "a", "", "b={path='../b'}", "");
    package(&dir.join("b"), "b", "", "", "fn answer() -> Int { 42 }");
    tato(&dir, "lock", true);
    tato(&dir, "test", true);
    let lock = fs::read(dir.join("tato.lock")).unwrap();
    package(&dir.join("b"), "b", "", "app={path='..'}", "");
    assert!(tato(&dir, "lock", false).contains("cycle"));
    assert_eq!(lock, fs::read(dir.join("tato.lock")).unwrap());
    fs::remove_dir_all(dir).unwrap();
}
