//! The process behind `--host`, which answers `extern fn` calls: one JSON request per line on its stdin, one JSON
//! reply per line on its stdout.

use serde_json::Value as Json;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
#[cfg(unix)]
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REPLY: u64 = 64 << 20;

pub struct Host {
    command: String,
    timeout: Duration,
    state: Mutex<State>,
}

enum State {
    Idle,
    Running(Proc),
    /// The conversation cannot be trusted any more, so every later call gets the same answer.
    Broken(String),
}

struct Proc {
    child: Child,
    requests: Option<Sender<String>>,
    replies: Receiver<Vec<u8>>,
    next: u64,
    killed: bool,
}

/// The process group of the running host, for the signal handler. 0 when there is none.
#[cfg(unix)]
static GROUP: AtomicI32 = AtomicI32::new(0);

/// A host has its own process group, so the terminal's Ctrl-C does not reach it: pass on the signals that end tato.
/// Changes process-wide handlers, so it is for the binary to call.
pub fn forward_signals() {
    #[cfg(unix)]
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        extern "C" fn forward(sig: libc::c_int) {
            let group = GROUP.load(Ordering::SeqCst);
            unsafe {
                if group > 0 {
                    // Not `sig`: a shell starts `&` jobs with SIGINT ignored.
                    libc::kill(-group, libc::SIGTERM);
                }
                libc::signal(sig, libc::SIG_DFL);
                libc::raise(sig);
            }
        }
        unsafe {
            if libc::signal(sig, forward as *const () as libc::sighandler_t) == libc::SIG_IGN {
                libc::signal(sig, libc::SIG_IGN);
            }
        }
    }
}

impl Host {
    /// Nothing is started until the first call.
    pub fn new(command: impl Into<String>) -> Host {
        Host { command: command.into(), timeout: TIMEOUT, state: Mutex::new(State::Idle) }
    }

    pub fn timeout(mut self, timeout: Duration) -> Host {
        self.timeout = timeout;
        self
    }

    /// The `ok` value of the reply, not yet checked against any type, or what went wrong.
    pub fn call(&self, name: &str, args: &Json) -> Result<Json, String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let State::Idle = *state {
            *state = match Proc::start(&self.command) {
                Ok(p) => State::Running(p),
                Err(e) => State::Broken(format!("cannot start the host `{}`: {}", self.command, e)),
            };
        }
        let p = match &mut *state {
            State::Running(p) => p,
            State::Broken(why) => return Err(why.clone()),
            State::Idle => unreachable!(),
        };
        match p.ask(name, args, self.timeout) {
            Ok(reply) => reply.map_err(|e| format!("the host answered with an error: {}", e)),
            Err(why) => {
                p.kill();
                let why = format!("the host `{}` {}", self.command, why);
                *state = State::Broken(why.clone());
                Err(why)
            }
        }
    }
}

impl Proc {
    fn start(command: &str) -> std::io::Result<Proc> {
        let mut sh = Command::new("sh");
        sh.arg("-c").arg(command).stdin(Stdio::piped()).stdout(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut sh, 0);
        let mut child = sh.spawn()?;
        #[cfg(unix)]
        GROUP.store(child.id() as i32, Ordering::SeqCst);
        let (mut stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let (requests, to_write) = channel::<String>();
        let (read, replies) = channel();
        // Both ends get a thread, so that a host that neither reads nor writes can still be timed out.
        std::thread::spawn(move || {
            for line in to_write {
                if stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let mut out = BufReader::new(stdout);
            loop {
                let mut line = vec![];
                match (&mut out).take(MAX_REPLY).read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if read.send(line).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        Ok(Proc { child, requests: Some(requests), replies, next: 1, killed: false })
    }

    /// Outer error: the protocol broke. Inner error: the host said `err`.
    fn ask(&mut self, name: &str, args: &Json, timeout: Duration) -> Result<Result<Json, String>, String> {
        let id = self.next;
        self.next += 1;
        let line = format!("{{\"id\":{},\"fn\":{},\"args\":{}}}\n", id, Json::from(name), args);
        // A failed send means the host is gone, which the read below reports with its exit status.
        let _ = self.requests.as_ref().unwrap().send(line);
        let line = match self.replies.recv_timeout(timeout) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) => return Err(format!("did not answer `{}` within {:?}", name, timeout)),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(match self.wait(Duration::from_secs(1)) {
                    Some(status) => format!("exited ({}) without answering `{}`", status, name),
                    None => format!("closed its stdout without answering `{}`", name),
                })
            }
        };
        let reply: Json = serde_json::from_slice(&line).map_err(|e| format!("answered `{}` with a line that is not valid JSON ({})", name, e))?;
        if reply.get("id").and_then(Json::as_u64) != Some(id) {
            return Err(format!("answered `{}` without the request's `id` ({})", name, id));
        }
        match (reply.get("ok"), reply.get("err")) {
            (Some(ok), None) => Ok(Ok(ok.clone())),
            (None, Some(Json::String(e))) => Ok(Err(e.clone())),
            (None, Some(_)) => Err(format!("answered `{}` with an `err` that is not text; `err` must be a string", name)),
            _ => Err(format!("answered `{}` with a reply that does not have exactly one of `ok` and `err`", name)),
        }
    }

    fn wait(&mut self, patience: Duration) -> Option<std::process::ExitStatus> {
        let until = Instant::now() + patience;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
                _ => return None,
            }
        }
    }

    fn kill(&mut self) {
        // Once only: after the group is gone its id can belong to somebody else.
        if std::mem::replace(&mut self.killed, true) {
            return;
        }
        self.requests = None;
        #[cfg(unix)]
        {
            let group = self.child.id() as i32;
            unsafe { libc::kill(-group, libc::SIGKILL) };
            let _ = GROUP.compare_exchange(group, 0, Ordering::SeqCst, Ordering::SeqCst);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        // End of input is how a host is told to finish.
        self.requests = None;
        self.wait(Duration::from_secs(2));
        // Also when the shell has exited: it may have left processes behind.
        self.kill();
    }
}
