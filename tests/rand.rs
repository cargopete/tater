use tato::{check_source, interp::Interp};

fn run(body: &str, seed: u64) -> String {
    let src = format!("fn main() -> Unit uses {{rand, io}} {{ {} () }}", body);
    let (items, diags) = check_source(&src);
    assert!(diags.is_empty(), "{diags:?}");
    let items = items.unwrap();
    let mut it = Interp::new(&src, &items);
    it.set_seed(seed);
    it.run_main().unwrap();
    it.output.join("\n")
}

#[test]
fn stable_stream_and_lists() {
    let body = "io.print(rand.int(0, 1000000)); io.print(rand.int(0, 1000000)); io.print(rand.choice([1, 2, 3])); io.print(rand.shuffle([1, 2, 3]));";
    assert_eq!(run(body, 0), run(body, 0));
    assert_ne!(run(body, 0), run(body, 1));
    assert_eq!(run("io.print(rand.int(0, 1000000)); io.print(rand.int(0, 1000000));", 0), "607535\n355700");
    assert_eq!(run("io.print(rand.choice([])); io.print(rand.shuffle([])); io.print(rand.int(-2, -1));", 4), "None\n[]\n-2");
}

#[test]
fn effect_required() {
    for expr in ["rand.int(0, 2)", "rand.choice([1])", "rand.shuffle([1])"] {
        let src = format!("fn main() -> Unit {{ let x = {expr}; () }}");
        assert!(check_source(&src).1.iter().any(|d| d.code == "E0301"));
    }
}

#[test]
fn invalid_bounds_fail() {
    let src = "fn main() -> Int uses {rand} { rand.int(3, 3) }";
    let items = check_source(src).0.unwrap();
    assert_eq!(Interp::new(src, &items).run_main().unwrap_err().code, "E0406");
}

#[test]
fn cli_record_replay() {
    let dir = std::env::temp_dir().join(format!("tato-rand-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("main.tato");
    let journal = dir.join("rand.json");
    std::fs::write(&src, "fn main() -> Int uses {rand} { rand.int(-100, 100) }").unwrap();
    let record = std::process::Command::new(env!("CARGO_BIN_EXE_tato")).arg("run").arg(&src).args(["--seed", "42", "--record"]).arg(&journal).output().unwrap();
    let replay = std::process::Command::new(env!("CARGO_BIN_EXE_tato")).arg("run").arg(&src).arg("--replay").arg(&journal).output().unwrap();
    assert!(record.status.success());
    assert!(replay.status.success());
    assert_eq!(record.stdout, replay.stdout);
    std::fs::remove_dir_all(dir).unwrap();
}
