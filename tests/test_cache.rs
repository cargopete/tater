use std::process::Command;

#[test]
fn cache_tracks_dependencies_effects_and_concurrent_writers() {
    let dir = std::env::temp_dir().join(format!("tato-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("tests.tato");
    let source = "fn noisy() -> Unit uses {io} { io.print(\"hello\") }\nfn a() -> Int { 1 }\nfn b() -> Int { a() }\ntest \"dependent\" { assert(b() > 0) }\ntest \"independent\" { assert(true) }\ntest \"effect\" { noisy() }\ntest \"direct\" { io.print(\"hello\") }\n";
    std::fs::write(&file, source).unwrap();
    let run = |extra: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_tato")).arg("test").arg(&file).arg("--json").args(extra).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().lines().map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(run(&[])[0]["cached"], false);
    let warm = run(&[]);
    assert_eq!(warm[0]["cached"], true);
    assert_eq!(warm[1]["cached"], true);
    assert_eq!(warm[2]["cached"], false);
    assert_eq!(warm[3]["cached"], false);
    std::fs::write(&file, source.replace("{ 1 }", "{ 222 }\n")).unwrap();
    let changed = run(&[]);
    assert_eq!(changed[0]["cached"], false);
    assert_eq!(changed[1]["cached"], true);
    assert_eq!(run(&["--no-cache"])[1]["cached"], false);
    std::fs::remove_dir_all(dir.join(".tato-test-cache")).unwrap();
    let mut children: Vec<_> =
        (0..4).map(|_| Command::new(env!("CARGO_BIN_EXE_tato")).arg("test").arg(&file).stdout(std::process::Stdio::null()).spawn().unwrap()).collect();
    for child in &mut children {
        assert!(child.wait().unwrap().success());
    }
    assert_eq!(run(&[])[0]["cached"], true);
    for entry in std::fs::read_dir(dir.join(".tato-test-cache")).unwrap() {
        std::fs::write(entry.unwrap().path(), "truncated").unwrap();
    }
    assert_eq!(run(&[])[0]["cached"], false);
    std::fs::remove_dir_all(dir).unwrap();
}
