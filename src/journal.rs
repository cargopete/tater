//! Versioned effect logs. Resume rebuilds interpreter state by replaying the durable prefix.
use crate::interp::Value;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;

#[derive(Serialize, Deserialize)]
struct Header {
    version: u32,
    source: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub call: String,
    pub args: Vec<Value>,
    pub result: Value,
    pub output: Vec<String>,
}

pub struct Journal {
    entries: Vec<Entry>,
    cursor: usize,
    writer: Option<File>,
}

impl Journal {
    pub fn open(path: &Path, source: &str, mode: &str) -> Result<Self, String> {
        let mut entries = Vec::new();
        let writer = if mode == "journal" {
            let mut f = OpenOptions::new().write(true).create_new(true).open(path).map_err(|e| e.to_string())?;
            writeln!(f, "{}", serde_json::to_string(&Header { version: 1, source: source.into() }).unwrap()).map_err(|e| e.to_string())?;
            f.sync_all().map_err(|e| e.to_string())?;
            Some(f)
        } else {
            if mode != "resume" && mode != "replay" {
                return Err("unknown journal mode".into());
            }
            let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
            let end = bytes.iter().rposition(|b| *b == b'\n').map(|i| i + 1).ok_or("incomplete journal header")?;
            if mode == "replay" && end != bytes.len() {
                return Err("incomplete journal record".into());
            }
            let text = std::str::from_utf8(&bytes[..end]).map_err(|e| e.to_string())?;
            let mut lines = text.lines();
            let header: Header = serde_json::from_str(lines.next().ok_or("missing header")?).map_err(|e| e.to_string())?;
            if header.version != 1 || header.source != source {
                return Err("journal version or source mismatch".into());
            }
            for line in lines {
                entries.push(serde_json::from_str(line).map_err(|e| e.to_string())?);
            }
            if mode == "resume" {
                let f = OpenOptions::new().append(true).open(path).map_err(|e| e.to_string())?;
                f.set_len(end as u64).map_err(|e| e.to_string())?;
                Some(f)
            } else {
                None
            }
        };
        Ok(Self { entries, cursor: 0, writer })
    }

    pub(crate) fn next(&mut self, call: &str, args: &[Value]) -> Result<Option<Entry>, String> {
        if let Some(entry) = self.entries.get(self.cursor) {
            if entry.call != call || entry.args != args {
                return Err(format!("journal divergence at call {}: expected {} {:?}, got {} {:?}", self.cursor + 1, entry.call, entry.args, call, args));
            }
            self.cursor += 1;
            return Ok(Some(entry.clone()));
        }
        if self.writer.is_none() {
            return Err(format!("journal divergence at call {}: unexpected {}", self.cursor + 1, call));
        }
        Ok(None)
    }

    pub(crate) fn record(&mut self, entry: Entry) -> Result<(), String> {
        let f = self.writer.as_mut().ok_or("read-only journal")?;
        writeln!(f, "{}", serde_json::to_string(&entry).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        self.entries.push(entry);
        self.cursor += 1;
        Ok(())
    }

    pub fn finish(&self) -> Result<(), String> {
        if self.cursor != self.entries.len() {
            return Err(format!("journal divergence at call {}: missing {}", self.cursor + 1, self.entries[self.cursor].call));
        }
        Ok(())
    }
}
