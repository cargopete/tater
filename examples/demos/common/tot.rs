//! A tot: one prompt in, one reply out. Live ones run the command in `TATO_TOT_CMD`; replayed ones come from a
//! recording and keep their original timing.

use super::{die, Args};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const SYSTEM: &str = "You write tato, a small typed language. All you know about it is the language tour in the prompt. \
Reply in exactly the format the task asks for, with nothing else.";

#[derive(Clone, Serialize, Deserialize)]
pub struct Reply {
    /// Wall time from sending the prompt to the last byte.
    pub ms: u64,
    pub out_tokens: Option<u64>,
    /// When each piece of `text` arrived: [milliseconds, characters so far].
    pub arrivals: Vec<(u64, usize)>,
    pub text: String,
    /// Diagnostic codes from tato: what fix-loop showed the tot before this reply, what arena got after it. Replays
    /// recompute them and compare.
    pub verdict: Vec<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Tot {
    pub name: String,
    /// What was asked for, and the exact model that answered.
    pub model: String,
    pub effort: String,
    pub answered_by: Option<String>,
    pub replies: Vec<Reply>,
}

#[derive(Serialize, Deserialize)]
pub struct Recording {
    pub recorded: String,
    pub machine: String,
    pub note: String,
    pub tots: Vec<Tot>,
}

impl Recording {
    pub fn load(rel: &str) -> Recording {
        serde_json::from_str(&super::read(rel)).unwrap_or_else(|e| die(&format!("{} is not a recording: {}", rel, e)))
    }
    pub fn save(&self, p: &Path) {
        std::fs::write(p, serde_json::to_string_pretty(self).unwrap() + "\n").unwrap_or_else(|e| die(&format!("cannot write {}: {}", p.display(), e)));
    }
}

impl Tot {
    pub fn new(name: &str, model: &str, effort: &str) -> Tot {
        Tot { name: name.into(), model: model.into(), effort: effort.into(), answered_by: None, replies: vec![] }
    }

    /// Calls the model. The command gets the prompt on stdin and `TOT_MODEL`, `TOT_EFFORT` and `TOT_SYSTEM` in its
    /// environment. It prints either plain text, or one JSON object per line: {"text"}, {"model"}, {"out_tokens"}.
    /// `on_text` sees the reply as it grows: milliseconds since the prompt, and the text so far.
    pub fn ask(&mut self, prompt: &str, on_text: &mut dyn FnMut(u64, &str)) -> Result<Reply, String> {
        let cmd = std::env::var("TATO_TOT_CMD").map_err(|_| "TATO_TOT_CMD is not set")?;
        let start = Instant::now();
        let mut child = Command::new("sh")
            .args(["-c", &cmd])
            .env("TOT_MODEL", &self.model)
            .env("TOT_EFFORT", &self.effort)
            .env("TOT_SYSTEM", SYSTEM)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run TATO_TOT_CMD: {}", e))?;
        // On its own thread, so a command that answers before it has read everything cannot deadlock us. One that
        // ignores its input is fine too, hence no error for a closed pipe.
        let (mut stdin, input) = (child.stdin.take().unwrap(), prompt.to_string());
        let feeder = std::thread::spawn(move || stdin.write_all(input.as_bytes()).ok());
        let mut r = Reply { ms: 0, out_tokens: None, arrivals: vec![], text: String::new(), verdict: vec![] };
        for line in BufReader::new(child.stdout.take().unwrap()).lines() {
            let line = line.map_err(|e| e.to_string())?;
            let now = start.elapsed().as_millis() as u64;
            match serde_json::from_str::<serde_json::Value>(&line) {
                Ok(v) if v.is_object() => {
                    if let Some(t) = v["text"].as_str() {
                        r.text.push_str(t);
                    }
                    if let Some(m) = v["model"].as_str() {
                        self.answered_by = Some(m.to_string());
                    }
                    if let Some(n) = v["out_tokens"].as_u64() {
                        r.out_tokens = Some(n);
                    }
                }
                _ => {
                    r.text.push_str(&line);
                    r.text.push('\n');
                }
            }
            let so_far = r.text.chars().count();
            match r.arrivals.last_mut() {
                Some(last) if last.1 == so_far => {}
                Some(last) if now < last.0 + 100 => last.1 = so_far,
                _ if so_far > 0 => r.arrivals.push((now, so_far)),
                _ => {}
            }
            on_text(now, &r.text);
        }
        r.ms = start.elapsed().as_millis() as u64;
        feeder.join().ok();
        match child.wait() {
            Ok(s) if s.success() && !r.text.is_empty() => Ok(r),
            Ok(s) => Err(format!("{}: TATO_TOT_CMD gave no reply ({})", self.name, s)),
            Err(e) => Err(e.to_string()),
        }
    }
}

impl Reply {
    /// Replays the reply `speed` times faster than it was written; 0 means all at once.
    pub fn play(&self, speed: u64, on_text: &mut dyn FnMut(u64, &str)) {
        let start = Instant::now();
        let mut ms = if speed == 0 { self.ms } else { 0 };
        while ms < self.ms {
            on_text(ms, &self.by(ms));
            std::thread::sleep(Duration::from_millis(40));
            ms = start.elapsed().as_millis() as u64 * speed;
        }
        on_text(self.ms, &self.text);
    }
    /// The part of the reply that had arrived by `ms`.
    pub fn by(&self, ms: u64) -> String {
        let n = self.arrivals.iter().take_while(|a| a.0 <= ms).last().map(|a| a.1).unwrap_or(0);
        self.text.chars().take(n).collect()
    }
    /// The first fenced block, or the whole reply if there is none.
    pub fn code(&self) -> String {
        fenced(&self.text)
    }
}

pub fn fenced(text: &str) -> String {
    let mut lines = text.lines().skip_while(|l| !l.trim_start().starts_with("```"));
    if lines.next().is_none() {
        return text.to_string();
    }
    let body: Vec<&str> = lines.take_while(|l| !l.trim_start().starts_with("```")).collect();
    body.join("\n") + "\n"
}

pub fn primer() -> String {
    super::read("examples/demos/common/primer.md")
}

/// Live mode needs a command. Nothing is called, and nothing can cost money, unless both the flag and this are set.
pub fn require_live(args: &Args) {
    if args.live && std::env::var_os("TATO_TOT_CMD").is_none() {
        die("--live calls a model. Set TATO_TOT_CMD to a command that reads a prompt on stdin and prints the reply,\nfor example TATO_TOT_CMD=examples/demos/common/claude.sh");
    }
    if args.save.is_some() && !args.live {
        die("--save records a live run; add --live");
    }
}
