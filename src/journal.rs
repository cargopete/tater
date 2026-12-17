//! Record and replay at the effect boundary: every call to an effectful host binding (`net.post`, `time.now`) crosses
//! `Journal::effect`, which either runs it and appends a line to a file, or serves the recorded result instead.
//! The format is documented in docs/journal.md.

use crate::interp::Value;
use crate::schema::encode;
use serde_json::{json, Value as Json};
use std::io::Write;
use std::sync::{Arc, Mutex};

/// The format version written in the header line.
pub const VERSION: u64 = 1;

/// A journal shared by every interpreter of one command (`tato test` makes one per test).
pub type Shared = Arc<Mutex<Journal>>;

pub enum Failure {
    /// The program and the journal disagree. This is the E0408 diagnostic.
    Mismatch(String),
    /// The journal could not be written.
    Io(String),
}

struct Entry {
    call: String,
    args: Vec<Json>,
    result: Json,
}

enum Mode {
    Record(Box<dyn Write + Send>),
    Replay(Vec<Entry>),
}

pub struct Journal {
    mode: Mode,
    seq: usize,
}

impl Journal {
    /// Starts a journal at `path`, replacing what is there, and writes the header.
    pub fn record(path: &str) -> Result<Shared, String> {
        let file = std::fs::File::create(path).map_err(|e| format!("cannot write {}: {}", path, e))?;
        Journal::record_to(Box::new(file))
    }

    pub fn record_to(mut out: Box<dyn Write + Send>) -> Result<Shared, String> {
        writeln!(out, "{}", json!({ "tato_journal": VERSION })).and_then(|_| out.flush()).map_err(|e| format!("cannot write the journal: {}", e))?;
        Ok(Arc::new(Mutex::new(Journal { mode: Mode::Record(out), seq: 0 })))
    }

    pub fn replay(path: &str) -> Result<Shared, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {}", path, e))?;
        Journal::replay_from(&text).map_err(|e| format!("{}: {}", path, e))
    }

    pub fn replay_from(text: &str) -> Result<Shared, String> {
        let mut lines = text.lines().enumerate();
        let bad = |n: usize, why: &str| format!("line {}: {}", n + 1, why);
        let (_, head) = lines.next().ok_or("empty journal: there is no header line")?;
        let head: Json = serde_json::from_str(head).map_err(|e| bad(0, &format!("the header is not JSON ({})", e)))?;
        match head.get("tato_journal").and_then(Json::as_u64) {
            Some(VERSION) => {}
            Some(v) => return Err(format!("journal format version {} is not supported (this tato reads version {})", v, VERSION)),
            None => return Err(bad(0, "the first line is not a journal header, `{\"tato_journal\": 1}`")),
        }
        let mut entries = vec![];
        for (n, line) in lines {
            let j: Json = serde_json::from_str(line).map_err(|e| bad(n, &format!("not JSON ({})", e)))?;
            if j["seq"].as_u64() != Some(entries.len() as u64) {
                return Err(bad(n, &format!("expected `seq` {}", entries.len())));
            }
            let (Some(call), Some(args)) = (j["call"].as_str(), j["args"].as_array()) else {
                return Err(bad(n, "an entry has a string `call` and an array `args`"));
            };
            let Some(result) = j.get("result") else { return Err(bad(n, "an entry has a `result`")) };
            entries.push(Entry { call: call.to_string(), args: args.clone(), result: result.clone() });
        }
        Ok(Arc::new(Mutex::new(Journal { mode: Mode::Replay(entries), seq: 0 })))
    }

    /// One effect call. Recording runs `live` and appends the call; replaying checks the call against the journal
    /// and returns the recorded result without running `live`.
    pub fn effect(&mut self, call: &str, args: &[Value], live: impl FnOnce() -> Value) -> Result<Value, Failure> {
        let seq = self.seq;
        self.seq += 1;
        let args: Vec<Json> = args.iter().map(encode).collect();
        match &mut self.mode {
            Mode::Record(out) => {
                let result = live();
                let line = json!({ "seq": seq, "call": call, "args": args, "result": encode(&result) });
                writeln!(out, "{}", line).and_then(|_| out.flush()).map_err(|e| Failure::Io(format!("cannot write the journal: {}", e)))?;
                Ok(result)
            }
            Mode::Replay(entries) => {
                let attempted = show(call, &args);
                let Some(e) = entries.get(seq) else {
                    return Err(Failure::Mismatch(format!(
                        "journal mismatch at seq {}: the journal has no entry {}; recorded: nothing, attempted: {}",
                        seq, seq, attempted
                    )));
                };
                if e.call != call || e.args != args {
                    return Err(Failure::Mismatch(format!("journal mismatch at seq {}: recorded: {}, attempted: {}", seq, show(&e.call, &e.args), attempted)));
                }
                decode(call, &e.result).ok_or_else(|| {
                    Failure::Mismatch(format!("journal mismatch at seq {}: the recorded result of {} is not a valid result of `{}`", seq, attempted, call))
                })
            }
        }
    }
}

/// `net.post("a", "b")`
fn show(call: &str, args: &[Json]) -> String {
    format!("{}({})", call, args.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(", "))
}

/// The result of each effect, from its JSON form.
fn decode(call: &str, j: &Json) -> Option<Value> {
    match call {
        "time.now" => j.as_i64().map(Value::Int),
        "net.post" => match (j.get("Ok"), j.get("Err").and_then(Json::as_str)) {
            (Some(Json::Null), None) => Some(Value::Variant("Ok".into(), vec![Value::Unit])),
            (None, Some(e)) => Some(Value::Variant("Err".into(), vec![Value::Text(e.to_string())])),
            _ => None,
        },
        _ => None,
    }
}
