use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tato::project::Cache;

const FIXTURE: &str = "tests/fixtures/modules/main.tato";

fn cli(command: &str, path: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_tato")).arg(command).arg(path).env_remove("TATO_STD").output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn application() {
    let path = Path::new(FIXTURE);
    cli("check", path);
    assert_eq!(cli("run", path).trim(), "=> 42");
    let view = cli("view", path);
    assert_eq!(view.matches("module ").count(), 5);
    assert!(view.contains("module http.client\n  imports: domain.price, std.math\n  public: total"));
    assert!(view.contains("module domain.price\n  imports: \n  public: base\n"));
}

fn fixture(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    for file in ["main.tato", "domain/price.tato", "domain/tax.tato", "http/client.tato", "std/math.tato"] {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::copy(Path::new(FIXTURE).parent().unwrap().join(file), path).unwrap();
    }
    dir.join("main.tato")
}

#[test]
fn cache_tracks_transitive_dependencies() {
    let path = fixture("cache");
    let mut cache = Cache::default();
    let check = |cache: &mut Cache| cache.check(&path, fs::read_to_string(&path).unwrap());
    check(&mut cache).unwrap();
    assert_eq!((cache.checks, cache.hits), (5, 0));
    check(&mut cache).unwrap();
    assert_eq!((cache.checks, cache.hits), (5, 5));
    let price = path.with_file_name("domain").join("price.tato");
    fs::write(&price, "pub fn base() -> Int { 21 }").unwrap();
    check(&mut cache).unwrap();
    // price -> client -> main changed. math and tax were reused.
    assert_eq!((cache.checks, cache.hits), (8, 7));
    fs::write(&price, "pub fn base() -> Bool { true }").unwrap();
    let failure = check(&mut cache).err().unwrap();
    assert!(failure.path.ends_with("http/client.tato"));
    assert!(check(&mut cache).is_err());
}

#[test]
fn cycle_across_directories() {
    let path = fixture("cycle");
    fs::write(path.with_file_name("domain").join("price.tato"), "use http.client").unwrap();
    let failure = Cache::default().check(&path, fs::read_to_string(&path).unwrap()).err().unwrap();
    assert!(failure.diagnostics[0].message.contains("http.client -> domain.price -> http.client"));
}

#[test]
fn visibility_and_import_syntax() {
    let path = Path::new(FIXTURE);
    for import in [
        "use domain.price as p",
        "use domain.*",
        "use domain.price\nfn main() -> Int { domain.price.amount() }",
        "use http.client\nfn main() -> Int { domain.price.base() }",
    ] {
        assert!(Cache::default().check(path, import.into()).is_err(), "{import}");
    }
}

#[test]
fn imported_effects_and_types() {
    let path = fixture("effects");
    fs::write(
        path.with_file_name("domain").join("price.tato"),
        "pub type Price = { value: Int }\npub fn show(p: Price) -> Unit uses {io} { io.print(text.from_int(p.value)) }",
    )
    .unwrap();
    let src = "use domain.price\nfn main() -> Unit { domain.price.show(domain.price.Price { value: 42 }) }";
    let failure = Cache::default().check(&path, src.into()).err().unwrap();
    assert_eq!(failure.diagnostics[0].code, "E0301", "{failure:?}");
    fs::write(&path, src.replace("Unit {", "Unit uses {io} {")).unwrap();
    assert_eq!(cli("run", &path).trim(), "42");
}

#[test]
fn runtime_error_names_the_module() {
    let path = fixture("runtime");
    fs::write(path.with_file_name("domain").join("price.tato"), "pub fn base() -> Int { 1 / 0 }").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tato")).arg("run").arg(path).env_remove("TATO_STD").output().unwrap();
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success());
    assert!(message.contains("price.tato:1:"), "{message}");
}
