//! `install.sh`, run against a local server that stands in for GitHub releases.
#![cfg(unix)]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
const CARGO_ROUTE: &str = "cargo install --locked --git https://github.com/cargopete/tato --bin tato";

/// Serves the files in `dir`. Anything else is a 404 with a body, which is what GitHub sends.
fn serve(dir: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let request = lines.next().unwrap().unwrap();
            lines.map_while(Result::ok).take_while(|l| !l.is_empty()).for_each(drop);
            let file = request.split(' ').nth(1).unwrap().trim_start_matches('/');
            let (status, body) = match fs::read(dir.join(file)) {
                Ok(b) => ("200 OK", b),
                Err(_) => ("404 Not Found", b"Not Found".to_vec()),
            };
            let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(&body);
        }
    });
    url
}

fn sha256(file: &Path) -> String {
    let tool = if cfg!(target_os = "macos") { "shasum -a 256" } else { "sha256sum" };
    let o = Command::new("sh").args(["-c", &format!("{tool} < \"$0\"")]).arg(file).output().unwrap();
    String::from_utf8(o.stdout).unwrap().split(' ').next().unwrap().to_string()
}

/// A fresh HOME, a `bin` directory of stubs that shadow system commands, and a release server.
struct Machine {
    dir: PathBuf,
    url: String,
}

impl Machine {
    fn new(name: &str) -> Machine {
        let dir = std::env::temp_dir().join(format!("tato-install-{}-{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&dir);
        for d in ["home", "bin", "release"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        let url = serve(dir.join("release"));
        Machine { dir, url }
    }

    /// Pretend to be another machine. `translated` is what sysctl says about Rosetta.
    fn pretend(&self, os: &str, arch: &str, translated: &str) {
        self.stub("uname", &format!("[ \"$1\" = -s ] && echo {os} || echo {arch}"));
        self.stub("sysctl", translated);
    }

    fn stub(&self, command: &str, body: &str) {
        let p = self.dir.join("bin").join(command);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// Publish `contents` for `target` with a correct checksum. Returns the path of the checksum file.
    fn publish(&self, target: &str, contents: &[u8]) -> PathBuf {
        let name = format!("tato-{target}");
        let asset = self.dir.join("release").join(&name);
        fs::write(&asset, contents).unwrap();
        let sum = self.dir.join("release").join(format!("{name}.sha256"));
        fs::write(&sum, format!("{}  {name}\n", sha256(&asset))).unwrap();
        sum
    }

    fn command(&self) -> Command {
        let mut c = Command::new("sh");
        let path = format!("{}:{SYSTEM_PATH}", self.dir.join("bin").display());
        c.env_clear().env("HOME", self.dir.join("home")).env("PATH", path).env("TATO_BASE_URL", &self.url).current_dir(&self.dir);
        c
    }

    fn install(&self) -> (i32, String) {
        run(self.command().arg(script()))
    }

    fn bin(&self) -> PathBuf {
        self.dir.join("home/.local/bin")
    }

    fn assert_nothing_installed(&self, why: &str) {
        let left: Vec<_> = fs::read_dir(self.bin()).map(|d| d.map(|e| e.unwrap().file_name()).collect()).unwrap_or_default();
        assert!(left.is_empty(), "{why}: {left:?}");
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("install.sh")
}

fn run(c: &mut Command) -> (i32, String) {
    let o = c.output().unwrap();
    (o.status.code().unwrap_or(-1), format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}

fn this_tato() -> Vec<u8> {
    fs::read(env!("CARGO_BIN_EXE_tato")).unwrap()
}

#[test]
fn installs_a_binary_that_matches_its_checksum() {
    let m = Machine::new("ok");
    m.pretend("Linux", "x86_64", "exit 1");
    m.publish("x86_64-unknown-linux-musl", &this_tato());
    let (code, out) = m.install();
    assert_eq!(code, 0, "{out}");
    let version = format!("tato {}", env!("CARGO_PKG_VERSION"));
    assert!(out.contains(&format!("installed {version} to {}/tato", m.bin().display())), "{out}");
    assert!(out.contains(&format!("export PATH=\"{}:$PATH\"", m.bin().display())), "{out}");
    assert_eq!(run(Command::new(m.bin().join("tato")).arg("--version")), (0, format!("{version}\n")));
    let left: Vec<_> = fs::read_dir(m.bin()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["tato"], "no temporary files stay behind");

    let path = format!("{}:{}:{SYSTEM_PATH}", m.bin().display(), m.dir.join("bin").display());
    let (code, out) = run(m.command().env("PATH", path).arg(script()));
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("export PATH"), "already first on PATH: {out}");
}

#[test]
fn installs_where_it_is_told() {
    let m = Machine::new("dir");
    m.pretend("Linux", "x86_64", "exit 1");
    m.publish("x86_64-unknown-linux-musl", &this_tato());
    let elsewhere = m.dir.join("some where/bin");
    let (code, out) = run(m.command().env("TATO_INSTALL_DIR", &elsewhere).arg(script()));
    assert_eq!(code, 0, "{out}");
    assert!(elsewhere.join("tato").is_file());
    m.assert_nothing_installed("TATO_INSTALL_DIR was set");
}

#[test]
fn a_checksum_mismatch_installs_nothing_and_keeps_the_old_binary() {
    let m = Machine::new("mismatch");
    m.pretend("Linux", "x86_64", "exit 1");
    m.publish("x86_64-unknown-linux-musl", &this_tato());
    let ran = m.dir.join("ran");
    let swapped = format!("#!/bin/sh\ntouch '{}'\n", ran.display());
    fs::write(m.dir.join("release/tato-x86_64-unknown-linux-musl"), swapped).unwrap();

    let (code, out) = m.install();
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("tato was not installed: checksum mismatch"), "{out}");
    m.assert_nothing_installed("mismatch");
    assert!(!ran.exists(), "ran a binary that failed its checksum");

    fs::write(m.bin().join("tato"), "old").unwrap();
    assert_eq!(m.install().0, 1);
    assert_eq!(fs::read_to_string(m.bin().join("tato")).unwrap(), "old");
}

#[test]
fn a_checksum_that_is_missing_or_not_a_checksum_installs_nothing() {
    let m = Machine::new("badsum");
    m.pretend("Linux", "x86_64", "exit 1");
    let sum = m.publish("x86_64-unknown-linux-musl", &this_tato());
    let good = fs::read_to_string(&sum).unwrap();
    let cases = ["".to_string(), "\n".into(), "<html>Not Found</html>\n".into(), good[..40].into(), format!("{good}{good}")];
    for bad in cases {
        fs::write(&sum, &bad).unwrap();
        let (code, out) = m.install();
        assert_eq!(code, 1, "{bad:?}: {out}");
        assert!(out.contains("is not a SHA-256"), "{bad:?}: {out}");
        m.assert_nothing_installed(&bad);
    }
    fs::remove_file(&sum).unwrap();
    let (code, out) = m.install();
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("there is no checksum at"), "{out}");
    m.assert_nothing_installed("no .sha256");
}

#[test]
fn a_binary_that_does_not_run_here_is_not_installed() {
    let m = Machine::new("norun");
    m.pretend("Linux", "x86_64", "exit 1");
    m.publish("x86_64-unknown-linux-musl", b"#!/bin/sh\nexit 1\n");
    let (code, out) = m.install();
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("does not run on this machine"), "{out}");
    m.assert_nothing_installed("broken binary");
}

#[test]
fn picks_the_binary_for_the_machine() {
    let cases = [
        ("Darwin", "arm64", "echo 0", "aarch64-apple-darwin"),
        ("Darwin", "x86_64", "exit 1", "x86_64-apple-darwin"),
        ("Darwin", "x86_64", "echo 1", "aarch64-apple-darwin"),
        ("Linux", "x86_64", "exit 1", "x86_64-unknown-linux-musl"),
        ("Linux", "aarch64", "exit 1", "aarch64-unknown-linux-musl"),
        ("Linux", "arm64", "exit 1", "aarch64-unknown-linux-musl"),
    ];
    for (i, (os, arch, translated, target)) in cases.into_iter().enumerate() {
        let m = Machine::new(&format!("target{i}"));
        m.pretend(os, arch, translated);
        m.publish(target, &this_tato());
        let (code, out) = m.install();
        assert_eq!(code, 0, "{os} {arch} ({translated}) should fetch {target}: {out}");
    }
}

#[test]
fn machines_without_a_binary_are_sent_to_cargo() {
    for (os, arch) in [("Linux", "riscv64"), ("MINGW64_NT-10.0", "x86_64"), ("FreeBSD", "amd64")] {
        let m = Machine::new(&format!("other-{arch}"));
        m.pretend(os, arch, "exit 1");
        let (code, out) = m.install();
        assert_eq!(code, 1, "{out}");
        assert!(out.contains(&format!("no release binary for {os} on {arch}")) && out.contains(CARGO_ROUTE), "{out}");
        m.assert_nothing_installed(os);
    }
}

#[test]
fn a_release_that_is_not_there_says_so() {
    let m = Machine::new("norelease");
    m.pretend("Linux", "x86_64", "exit 1");
    let (code, out) = m.install();
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("could not download") && out.contains(CARGO_ROUTE), "{out}");
    m.assert_nothing_installed("404");
}

#[test]
fn asks_github_for_the_latest_release_or_the_one_named() {
    let m = Machine::new("urls");
    m.pretend("Linux", "x86_64", "exit 1");
    m.stub("curl", &format!("for a; do case $a in https*) echo \"$a\" >> {}/asked ;; esac; done; exit 22", m.dir.display()));
    for version in ["", "v9.9.9", "9.9.9"] {
        let (code, out) = run(m.command().env_remove("TATO_BASE_URL").env("TATO_VERSION", version).arg(script()));
        assert_eq!(code, 1, "{out}");
    }
    let releases = "https://github.com/cargopete/tato/releases";
    let named = format!("{releases}/download/v9.9.9/tato-x86_64-unknown-linux-musl");
    let want = [format!("{releases}/latest/download/tato-x86_64-unknown-linux-musl"), named.clone(), named];
    assert_eq!(fs::read_to_string(m.dir.join("asked")).unwrap().lines().collect::<Vec<_>>(), want);
}

/// `curl | sh` runs whatever arrived. A download cut off at any line must do nothing at all.
#[test]
fn a_truncated_script_does_nothing() {
    let m = Machine::new("truncated");
    m.pretend("Linux", "x86_64", "exit 1");
    m.publish("x86_64-unknown-linux-musl", &this_tato());
    let full = fs::read_to_string(script()).unwrap();
    let lines: Vec<&str> = full.lines().collect();
    let pipe = |text: String| {
        let mut sh = m.command().stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let _ = sh.stdin.take().unwrap().write_all(text.as_bytes());
        sh.wait().unwrap().success()
    };
    for n in 0..lines.len() {
        pipe(lines[..n].join("\n"));
        assert!(!m.dir.join("home/.local").exists(), "acted on the first {n} lines of install.sh");
    }
    assert!(pipe(full.clone()) && m.bin().join("tato").is_file(), "the whole script, piped, installs");
}
