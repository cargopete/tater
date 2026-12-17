use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

struct Watch(Child, std::path::PathBuf);

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_dir_all(&self.1);
    }
}

fn until(lines: &Receiver<String>, expected: &str) {
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let line = lines.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())).expect("watch output timed out");
        if line.contains(expected) {
            return;
        }
    }
}

#[test]
fn watch_reloads_atomic_saves_and_recovers_from_errors() {
    let dir = std::env::temp_dir().join(format!("tato-watch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.tato");
    std::fs::write(&path, "fn main() -> Int { 1 }").unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_tato")).args(["run", "--watch"]).arg(&path).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut watch = Watch(child, dir.clone());
    let (send, lines) = mpsc::channel();
    let stdout = watch.0.stdout.take().unwrap();
    let stderr = watch.0.stderr.take().unwrap();
    let out = send.clone();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if out.send(line.unwrap()).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines() {
            if send.send(line.unwrap()).is_err() {
                break;
            }
        }
    });
    until(&lines, "=> 1");
    let pending = dir.join("pending");
    std::fs::write(&pending, "fn main() -> Int { 2 }").unwrap();
    std::fs::rename(&pending, &path).unwrap();
    until(&lines, "=> 2");
    std::fs::write(&path, "fn main() -> Int { true }").unwrap();
    until(&lines, "error[E0201]");
    std::fs::write(&path, "fn main() -> Int { 3 }").unwrap();
    until(&lines, "=> 3");
    std::fs::remove_file(&path).unwrap();
    std::thread::sleep(Duration::from_millis(30));
    std::fs::write(&path, "fn main() -> Int { 4 }").unwrap();
    until(&lines, "=> 4");
}
