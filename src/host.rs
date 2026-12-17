//! The process behind `--host`, which answers `extern fn` calls: one JSON request per line on its stdin, one JSON
//! reply per line on its stdout.

use serde_json::Value as Json;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicUsize;
#[cfg(unix)]
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_REPLY: u64 = 64 << 20;

/// The version in the first line of a journal.
pub const JOURNAL_VERSION: u64 = 1;

pub struct Host {
    command: String,
    timeout: Duration,
    state: Mutex<State>,
    journal: Mutex<Journal>,
    calls: AtomicUsize,
}

/// What `--record` and `--replay` keep: one NDJSON line per request to the host, after a header line
/// `{"tato_journal":1}`. A line is `{"seq":1,"fn":"classify","args":{...},"ok":<reply>}`, or `"err":"why"` where the
/// host answered with an error, and `"error":"..."` where the request was a retry with the decoder's complaint.
enum Journal {
    Off,
    Record(File, u64),
    /// Entries, and how many have been served.
    Replay(Vec<Json>, usize),
}

/// One request to the host.
pub struct Request<'a> {
    pub name: &'a str,
    pub args: &'a Json,
    /// JSON Schema of the declared return type, for a host that can use it (a model asked for structured output).
    pub returns: Option<&'a Json>,
    /// Set when this repeats the last request because its reply did not decode: what the decoder said.
    pub error: Option<&'a str>,
}

/// Why a call produced no reply.
#[derive(Debug)]
pub enum Failure {
    /// The host is broken, or answered `err`.
    Host(String),
    /// A replayed journal does not fit the run.
    Journal(String),
}

impl Failure {
    pub fn message(&self) -> &str {
        match self {
            Failure::Host(m) | Failure::Journal(m) => m,
        }
    }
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
        Host { command: command.into(), timeout: TIMEOUT, state: Mutex::new(State::Idle), journal: Mutex::new(Journal::Off), calls: AtomicUsize::new(0) }
    }

    /// Answers from the journal at `path` and starts no process.
    pub fn replay(path: &str) -> Result<Host, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read the journal `{}`: {}", path, e))?;
        let mut lines = text.lines().filter(|l| !l.trim().is_empty());
        let bad = |what: String| format!("`{}` is not a tato journal: {}", path, what);
        let header: Json =
            serde_json::from_str(lines.next().ok_or_else(|| bad("it is empty".into()))?).map_err(|e| bad(format!("the first line is not JSON ({})", e)))?;
        match header.get("tato_journal").and_then(Json::as_u64) {
            Some(JOURNAL_VERSION) => {}
            Some(v) => return Err(bad(format!("it is version {}, and this tato reads version {}", v, JOURNAL_VERSION))),
            None => return Err(bad("the first line is not `{\"tato_journal\":1}`".into())),
        }
        let mut entries = vec![];
        for (i, l) in lines.enumerate() {
            let e: Json = serde_json::from_str(l).map_err(|e| bad(format!("entry {} is not JSON ({})", i + 1, e)))?;
            if e.get("fn").and_then(Json::as_str).is_none() || e.get("args").is_none() || e.get("ok").is_some() == e.get("err").is_some() {
                return Err(bad(format!("entry {} needs `fn`, `args` and one of `ok` and `err`", i + 1)));
            }
            entries.push(e);
        }
        let host = Host::new("");
        *host.journal.lock().unwrap() = Journal::Replay(entries, 0);
        Ok(host)
    }

    /// Writes every request and reply to a new journal at `path`.
    pub fn record(self, path: &str) -> Result<Host, String> {
        let mut f = File::create(path).map_err(|e| format!("cannot write the journal `{}`: {}", path, e))?;
        writeln!(f, "{{\"tato_journal\":{}}}", JOURNAL_VERSION).map_err(|e| format!("cannot write the journal `{}`: {}", path, e))?;
        *self.journal.lock().unwrap() = Journal::Record(f, 0);
        Ok(self)
    }

    /// How many requests have been made, answered from the host or from a journal.
    pub fn calls(&self) -> usize {
        self.calls.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn timeout(mut self, timeout: Duration) -> Host {
        self.timeout = timeout;
        self
    }

    /// The `ok` value of the reply, not yet checked against any type, or what went wrong.
    pub fn call(&self, name: &str, args: &Json) -> Result<Json, String> {
        self.ask(&Request { name, args, returns: None, error: None }).map_err(|f| f.message().to_string())
    }

    /// As `call`, for a request that may carry the return schema and the complaint about the last reply.
    pub fn ask(&self, req: &Request) -> Result<Json, Failure> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut journal = self.journal.lock().unwrap_or_else(|e| e.into_inner());
        if let Journal::Replay(entries, next) = &mut *journal {
            return replay_one(entries, next, req);
        }
        let reply = self.call_process(req).map_err(Failure::Host);
        if let Journal::Record(file, seq) = &mut *journal {
            let mut e = serde_json::json!({"seq": *seq + 1, "fn": req.name, "args": req.args});
            match &reply {
                Ok(Ok(ok)) => e["ok"] = ok.clone(),
                Ok(Err(why)) => e["err"] = Json::from(why.as_str()),
                // The conversation broke: there is no reply to keep.
                Err(_) => {}
            }
            if let Some(error) = req.error {
                e["error"] = Json::from(error);
            }
            if e.get("ok").is_some() || e.get("err").is_some() {
                *seq += 1;
                let _ = writeln!(file, "{}", e).and_then(|_| file.flush());
            }
        }
        reply?.map_err(|e| Failure::Host(format!("the host answered with an error: {}", e)))
    }

    /// Outer error: the protocol broke. Inner error: the host said `err`.
    fn call_process(&self, req: &Request) -> Result<Result<Json, String>, String> {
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
        match p.ask(req, self.timeout) {
            Ok(reply) => Ok(reply),
            Err(why) => {
                p.kill();
                let why = format!("the host `{}` {}", self.command, why);
                *state = State::Broken(why.clone());
                Err(why)
            }
        }
    }
}

/// The next entry of a journal, if it is the call the program is making.
fn replay_one(entries: &[Json], next: &mut usize, req: &Request) -> Result<Json, Failure> {
    let seq = *next + 1;
    let attempted = format!("{}({})", req.name, req.args);
    let Some(e) = entries.get(*next) else {
        let msg = format!("the journal has {} entries and the program made call {}, `{}`", entries.len(), seq, attempted);
        return Err(Failure::Journal(msg));
    };
    *next += 1;
    let (name, args) = (e["fn"].as_str().unwrap_or_default(), &e["args"]);
    if name != req.name || args != req.args {
        let msg = format!("call {} of the journal is `{}({})`, and the program made `{}`", seq, name, args, attempted);
        return Err(Failure::Journal(msg));
    }
    match (e.get("ok"), e.get("err").and_then(Json::as_str)) {
        (Some(ok), _) => Ok(ok.clone()),
        (_, Some(why)) => Err(Failure::Host(format!("the host answered with an error: {}", why))),
        _ => Err(Failure::Journal(format!("call {} of the journal has neither `ok` nor `err`", seq))),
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
    fn ask(&mut self, req: &Request, timeout: Duration) -> Result<Result<Json, String>, String> {
        let (name, id) = (req.name, self.next);
        self.next += 1;
        // Written by hand, so that the keys come in the order the documentation gives.
        let mut line = format!("{{\"id\":{},\"fn\":{},\"args\":{}", id, Json::from(name), req.args);
        if let Some(returns) = req.returns {
            line.push_str(&format!(",\"returns\":{}", returns));
        }
        if let Some(error) = req.error {
            line.push_str(&format!(",\"error\":{}", Json::from(error)));
        }
        line.push_str("}\n");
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
