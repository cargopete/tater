use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn fixture(name: &str, source: &str) -> (PathBuf, Command) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("target/files-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.tato");
    fs::write(&file, source).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tato"));
    cmd.arg("run").arg(file);
    (dir, cmd)
}

#[test]
fn transform_and_record() {
    let (dir, mut cmd) = fixture("example", include_str!("../examples/files.tato"));
    fs::write(dir.join("name.txt"), "世界\r\n").unwrap();
    let log = dir.join("journal");
    let out = cmd.arg("--fs-root").arg(&dir).arg("--record").arg(&log).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(fs::read(dir.join("greeting.txt")).unwrap(), "Hello, 世界\r\n".as_bytes());
    let lines: Vec<serde_json::Value> = fs::read_to_string(log).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["version"], 1);
    assert_eq!(lines[1]["binding"], "fs.read");
    assert_eq!(lines[2]["binding"], "fs.write");
    assert_eq!(lines[3]["binding"], "io.print");
    assert_eq!(lines[2]["seq"], 1);
    assert_eq!(lines[2]["args"][1]["Text"], "Hello, 世界\r\n");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn missing_effect() {
    let (dir, mut cmd) = fixture("effect", r#"fn main() -> Result<Text, Text> { fs.read("x") }"#);
    let out = cmd.output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("E0301"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn denied_paths() {
    let (dir, mut cmd) = fixture(
        "escape",
        r#"
fn main() -> Unit uses {fs} {
  assert(is_err(fs.read("../outside")));
  assert(is_err(fs.write("../new", "x")));
  assert(is_err(fs.exists("../outside")));
  assert(is_err(fs.read("link/outside")));
  assert(is_err(fs.append("link/outside", "x")))
}"#,
    );
    let root = dir.join("root");
    fs::create_dir(&root).unwrap();
    fs::write(dir.join("outside"), "safe").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("..", root.join("link")).unwrap();
    let log = dir.join("log");
    let out = cmd.arg("--fs-root").arg(root).arg("--record").arg(&log).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(fs::read(dir.join("outside")).unwrap(), b"safe");
    assert!(!dir.join("new").exists());
    assert_eq!(fs::read_to_string(log).unwrap().matches("\"Err\"").count(), 5);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn streams_and_no_ambient_files() {
    let (dir, mut cmd) = fixture(
        "streams",
        r#"
fn main() -> Result<Unit, Text> uses {io, fs} {
  assert(is_err(fs.read("Cargo.toml")));
  let first = io.read_line()?;
  let rest = io.read_stdin()?;
  io.eprint(first);
  io.print(rest);
  Ok(())
}"#,
    );
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"first\nrest").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.stderr, b"first\n\n");
    assert_eq!(out.stdout, b"rest\n=> Ok(())\n");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn paths_and_files() {
    let (dir, mut cmd) = fixture(
        "ops",
        r#"
fn filename() -> Text { path.join("sub", "a.txt") }
fn main() -> Result<Unit, Text> uses {fs} {
  let p = filename();
  assert(path.extension(p) == "txt");
  assert(path.basename(p) == "a.txt");
  fs.mkdir(path.dirname(p))?;
  fs.write(p, "A")?;
  fs.append(p, "B")?;
  assert(fs.read_bytes(p)? == [65, 66]);
  assert(fs.list_dir("sub")? == ["a.txt"]);
  assert(fs.exists(p)?);
  fs.remove(p)?;
  assert(fs.exists(p)? == false);
  Ok(())
}"#,
    );
    let out = cmd.arg("--fs-root").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(out.stdout, b"=> Ok(())\n");
    fs::remove_dir_all(dir).unwrap();
}
