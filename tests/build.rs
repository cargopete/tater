use std::fs;
use std::path::Path;
use std::process::Command;

const TATO: &str = env!("CARGO_BIN_EXE_tato");

fn compare(name: &str, src: &str, success: bool) -> String {
    let dir = Path::new(TATO).with_file_name(format!("build-{}-{name}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let file = dir.join("main.tato");
    fs::write(&file, src).unwrap();
    let expected = Command::new(TATO).arg("run").arg(&file).output().unwrap();
    assert_eq!(expected.status.success(), success, "{name}: {}", String::from_utf8_lossy(&expected.stderr));
    let bin = dir.join("app");
    let input = if name == "hello" { &dir } else { &file };
    let build = Command::new(TATO).arg("build").arg(input).arg("-o").arg(&bin).output().unwrap();
    assert!(build.status.success(), "{name}: {}", String::from_utf8_lossy(&build.stderr));
    fs::remove_file(file).unwrap();
    let actual = Command::new(bin).current_dir(&dir).env_clear().env("PATH", "").output().unwrap();
    assert_eq!(actual, expected, "{name}");
    fs::remove_dir_all(dir).unwrap();
    String::from_utf8(build.stdout).unwrap()
}

#[test]
fn standalone_examples() {
    for (name, src) in [
        (
            "arena",
            concat!(
                include_str!("../examples/demos/arena/nearest.tato"),
                "\n",
                include_str!("../examples/demos/arena/given.tato"),
                "\n",
                include_str!("../examples/demos/arena/verify.tato")
            ),
        ),
        ("hello", include_str!("../examples/hello-tot/main.tato")),
        ("events", include_str!("../examples/events.tato")),
        ("shop", include_str!("../examples/shop.tato")),
        ("indexer", include_str!("../examples/nuthatch/indexer.tato")),
        ("raft", include_str!("../examples/raft/raft.tato")),
    ] {
        compare(name, src, true);
    }
}

#[test]
fn scalar_calls_and_runtime_diagnostics() {
    let report = compare("mixed", "fn twice(x: Int) -> Int { x * 2 } fn main() -> Text { text.from_int(twice(21)) }", true);
    assert!(report.contains("native  twice"));
    assert!(report.contains("1 of 2 functions"));
    compare("branch", "fn safe(x: Int) -> Bool { x == 0 || 12 / x > 1 } fn main() -> Bool { safe(0) }", true);
    compare("contract", "fn positive(x: Int) -> Int requires x > 0 { x } fn main() -> Int { positive(0) }", false);
    compare("trap", "fn divide(x: Int) -> Int { 42 / x } fn main() -> Int { divide(0) }", false);
}

#[test]
fn bad_input_leaves_destination_alone() {
    let file = Path::new(TATO).with_file_name(format!("invalid-{}.tato", std::process::id()));
    fs::write(&file, "fn main() -> Int { true }").unwrap();
    let result = Command::new(TATO).arg("build").arg(&file).arg("-o").arg(&file).output().unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("error["));
    assert_eq!(fs::read_to_string(&file).unwrap(), "fn main() -> Int { true }");
    fs::remove_file(file).unwrap();
}
