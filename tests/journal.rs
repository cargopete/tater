use std::process::Command;

fn run(src: &std::path::Path, mode: &str, log: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_tato")).arg("run").arg(src).arg(mode).arg(log).output().unwrap()
}

#[test]
fn replay_resume_and_migrate() {
    let dir = std::env::temp_dir().join(format!("tato-journal-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("main.tato");
    let log = dir.join("run.jsonl");
    std::fs::write(&src, "fn main() -> Unit uses {io, time} { io.print(time.now()); io.print(42); () }").unwrap();
    let recorded = run(&src, "--journal", &log);
    assert!(recorded.status.success(), "{}", String::from_utf8_lossy(&recorded.stderr));
    let replayed = run(&src, "--replay", &log);
    assert!(replayed.status.success());
    assert_eq!(recorded.stdout, replayed.stdout);
    assert!(!run(&src, "--journal", &log).status.success());
    let bytes = std::fs::read_to_string(&log).unwrap();
    let lines: Vec<_> = bytes.split_inclusive('\n').collect();
    for boundary in 1..=lines.len() {
        let checkpoint = dir.join("checkpoint.jsonl");
        std::fs::write(&checkpoint, lines[..boundary].concat()).unwrap();
        let resumed = run(&src, "--resume", &checkpoint);
        assert!(resumed.status.success(), "{}", String::from_utf8_lossy(&resumed.stderr));
        // Before the clock result is durable, its value is allowed to change.
        if boundary > 1 {
            assert_eq!(recorded.stdout, resumed.stdout);
        }
    }
    let damaged = bytes.replacen("\"call\":\"time.now\"", "\"call\":\"net.post\"", 1);
    std::fs::write(&log, damaged).unwrap();
    let mismatch = run(&src, "--replay", &log);
    assert!(!mismatch.status.success());
    assert!(String::from_utf8_lossy(&mismatch.stderr).contains("call 1"));
    std::fs::write(&log, format!("{}{{", bytes)).unwrap();
    assert!(!run(&src, "--replay", &log).status.success());
    assert!(run(&src, "--resume", &log).status.success());
    std::fs::remove_dir_all(dir).unwrap();
}
