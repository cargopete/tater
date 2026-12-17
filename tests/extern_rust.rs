//! `extern rust` blocks: native builds, cached `tato run`, signature diagnostics and toolchain errors.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato_with(cache: &Path, path_env: Option<&str>, args: &[&str]) -> (i32, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tato"));
    cmd.args(args).current_dir(root()).env("TATO_CACHE_DIR", cache);
    if let Some(p) = path_env {
        cmd.env("PATH", p);
    }
    let o = cmd.output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn cache(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tato-extern-test-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&d);
    d
}

fn workdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tato-extern-work-{}-{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn example_builds_and_output_matches_expected() {
    let cache = cache("example");
    let work = workdir("example");
    let bin = work.join("extern-rust-block");
    let (c, out, err) = tato_with(&cache, None, &["build", "examples/extern-rust-block/main.tato", "-o", bin.to_str().unwrap()]);
    assert_eq!(c, 0, "stdout:\n{}\nstderr:\n{}", out, err);
    let run = Command::new(&bin).output().unwrap();
    assert!(run.status.success(), "stderr: {}", String::from_utf8_lossy(&run.stderr));
    let expected = fs::read_to_string(root().join("examples/extern-rust-block/expected.txt")).unwrap();
    assert_eq!(String::from_utf8_lossy(&run.stdout), expected);

    // `tato run` uses the cached native build and prints the same thing.
    let (c, out, err) = tato_with(&cache, None, &["run", "examples/extern-rust-block/main.tato"]);
    assert_eq!(c, 0, "stderr:\n{}", err);
    assert_eq!(out, expected);
    // The directory form of the argument works too.
    let bin2 = work.join("extern-dir");
    let (c, _, err) = tato_with(&cache, None, &["build", "examples/extern-rust-block", "-o", bin2.to_str().unwrap()]);
    assert_eq!(c, 0, "stderr:\n{}", err);
    let _ = fs::remove_dir_all(&cache);
    let _ = fs::remove_dir_all(&work);
}

#[test]
fn signature_mismatch_points_at_the_tato_declaration() {
    let cache = cache("mismatch");
    let work = workdir("mismatch");
    fs::write(
        work.join("main.tato"),
        "extern rust \"impl.rs\" {\n  fn add(a: Int, b: Int) -> Int\n}\nfn main() -> Unit uses {io} {\n  io.print(text.from_int(add(1, 2)))\n}\n",
    )
    .unwrap();
    fs::write(work.join("impl.rs"), "pub fn add(a: i64, b: i64) -> String { format!(\"{}\", a + b) }\n").unwrap();
    let (c, _, err) = tato_with(&cache, None, &["build", work.join("main.tato").to_str().unwrap(), "-o", work.join("bin").to_str().unwrap()]);
    assert_eq!(c, 1, "stderr:\n{}", err);
    assert!(err.contains("error[E0201]"), "stderr:\n{}", err);
    assert!(err.contains("does not match its tato declaration"), "stderr:\n{}", err);
    assert!(err.contains("main.tato:2:"), "diagnostic should point at the `fn add` line:\n{}", err);
    let _ = fs::remove_dir_all(&cache);
    let _ = fs::remove_dir_all(&work);
}

#[test]
fn missing_toolchain_error_names_what_is_missing() {
    let cache = cache("toolchain");
    let work = workdir("toolchain");
    let empty = work.join("empty-path");
    fs::create_dir_all(&empty).unwrap();
    let (c, _, err) =
        tato_with(&cache, Some(empty.to_str().unwrap()), &["build", "examples/extern-rust-block/main.tato", "-o", work.join("bin").to_str().unwrap()]);
    assert_eq!(c, 1, "stderr:\n{}", err);
    assert!(err.contains("missing Rust toolchain"), "stderr:\n{}", err);
    assert!(err.contains("cargo") && err.contains("rustc"), "stderr:\n{}", err);
    assert!(err.contains("rustup"), "stderr:\n{}", err);
    let _ = fs::remove_dir_all(&work);
}

#[test]
fn extern_effects_are_checked_on_the_tato_side() {
    let src = "extern rust \"impl.rs\" {\n  fn noisy(x: Int) -> Int uses {io}\n}\nfn pure() -> Int { noisy(1) }\n";
    let (_, d) = tato::check_source(src);
    assert_eq!(d.iter().map(|d| d.code).collect::<Vec<_>>(), vec!["E0301"]);
    let ok = "extern rust \"impl.rs\" {\n  fn noisy(x: Int) -> Int uses {io}\n}\nfn caller() -> Int uses {io} { noisy(1) }\n";
    assert!(tato::check_source(ok).1.is_empty());
}

#[test]
fn records_lists_options_results_and_sums_cross_the_boundary() {
    let cache = cache("types");
    let work = workdir("types");
    fs::write(
        work.join("main.tato"),
        r#"type Point = { x: Int, y: Int }
type Shape = Dot | Box(Int, Int)

extern rust "impl.rs" {
  fn move_point(p: Point) -> Point
  fn area(s: Shape) -> Int
  fn total(xs: List<Int>) -> Int
  fn half(n: Int) -> Result<Int, Text>
  fn find(xs: List<Int>, target: Int) -> Option<Int>
}

fn main() -> Unit uses {io} {
  let p = move_point(Point { x: 1, y: 2 });
  let a = area(Box(3, 4));
  let s = total([1, 2, 3]);
  let r = match half(4) { Ok(x) => x, Err(_) => 0 };
  let o = match find([5, 6], 6) { Some(x) => x, None => 0 };
  io.print(text.from_int(p.x + p.y + a + s + r + o))
}
"#,
    )
    .unwrap();
    fs::write(
        work.join("impl.rs"),
        r#"pub fn move_point(p: Point) -> Point {
    Point { x: p.x + 1, y: p.y + 1 }
}
pub fn area(s: Shape) -> i64 {
    match s {
        Shape::Dot => 0,
        Shape::Box(w, h) => w * h,
    }
}
pub fn total(xs: Vec<i64>) -> i64 {
    xs.iter().sum()
}
pub fn half(n: i64) -> Result<i64, String> {
    if n > 0 { Ok(n / 2) } else { Err("negative".into()) }
}
pub fn find(xs: Vec<i64>, target: i64) -> Option<i64> {
    xs.into_iter().find(|x| *x == target)
}
"#,
    )
    .unwrap();
    let bin = work.join("types-bin");
    let (c, out, err) = tato_with(&cache, None, &["build", work.join("main.tato").to_str().unwrap(), "-o", bin.to_str().unwrap()]);
    assert_eq!(c, 0, "stdout:\n{}\nstderr:\n{}", out, err);
    let run = Command::new(&bin).output().unwrap();
    assert!(run.status.success(), "stderr: {}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout), "31\n");
    let _ = fs::remove_dir_all(&cache);
    let _ = fs::remove_dir_all(&work);
}
