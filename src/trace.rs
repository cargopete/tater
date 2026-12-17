//! `tato trace`: replay an NDJSON event log through a `machine` and report the first event that breaks it.
//!
//! A machine that passes `tato check` has no path to a `never` state (E0505), so a replay can only break by an event
//! with no transition, or by a line that cannot be read.
//!
//! The machine is simulated directly from its declaration, one line at a time, so a log of any length runs
//! in constant memory and without the interpreter's recursion limit.

use crate::ast::{Item, Machine};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::io::BufRead;

/// Why a replay stopped.
#[derive(Debug, Clone, PartialEq)]
pub enum BreakKind {
    /// The current state has no transition for the event.
    NoTransition,
    /// The line is not JSON, or names no event.
    BadLine(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Break {
    /// 1-based line of the log.
    pub line: usize,
    /// The state the machine was in before the line.
    pub state: String,
    /// The event named by the line, if it could be read.
    pub event: Option<String>,
    pub kind: BreakKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub machine: String,
    /// Events applied successfully.
    pub events: usize,
    /// State after the last applied event.
    pub state: String,
    pub is_final: bool,
    pub broke: Option<Break>,
}

impl Break {
    pub fn message(&self) -> String {
        let ev = self.event.as_deref().unwrap_or("?");
        match &self.kind {
            BreakKind::NoTransition => format!("state `{}` has no transition on event `{}`", self.state, ev),
            BreakKind::BadLine(why) => why.clone(),
        }
    }
}

pub fn find_machine<'a>(items: &'a [Item], name: &str) -> Option<&'a Machine> {
    items.iter().find_map(|it| match it {
        Item::Machine(m) if m.name == name => Some(m),
        _ => None,
    })
}

/// The event a log line stands for: a JSON string, or an object whose `field` is a string.
fn event_of(v: &Value, field: &str) -> Result<String, String> {
    match v {
        Value::String(s) => Ok(s.clone()),
        Value::Object(o) => match o.get(field) {
            Some(Value::String(s)) => Ok(s.clone()),
            Some(_) => Err(format!("`{}` is not a string", field)),
            None => Err(format!("no `{}` field", field)),
        },
        _ => Err("expected a JSON string or object".to_string()),
    }
}

/// Replay `log` through `m`. `field` names the key that holds the event in object lines.
/// Blank lines are skipped. Stops at the first break.
pub fn replay(m: &Machine, log: impl BufRead, field: &str) -> std::io::Result<Report> {
    let step: HashMap<(&str, &str), &str> = m.trans.iter().map(|t| ((t.from.0.as_str(), t.event.as_str()), t.to.0.as_str())).collect();
    let finals: BTreeSet<&str> = m.finals.iter().map(|f| f.0.as_str()).collect();
    let mut state = m.initial.0.as_str();
    let mut events = 0;
    let mut broke = None;
    for (i, line) in log.lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let at = |kind, event: Option<String>| Break { line: i + 1, state: state.to_string(), event, kind };
        let event = match serde_json::from_str::<Value>(&line).map_err(|e| format!("not valid JSON ({})", e)).and_then(|v| event_of(&v, field)) {
            Ok(e) => e,
            Err(why) => {
                broke = Some(at(BreakKind::BadLine(format!("line is unusable: {}", why)), None));
                break;
            }
        };
        let Some(&to) = step.get(&(state, event.as_str())) else {
            broke = Some(at(BreakKind::NoTransition, Some(event)));
            break;
        };
        state = to;
        events += 1;
    }
    Ok(Report { machine: m.name.clone(), events, state: state.to_string(), is_final: finals.contains(state), broke })
}

/// The `--json` document. Its schema is `tests/schema/trace.json`.
pub fn to_json(file: &str, r: &Report) -> Value {
    let broke = r.broke.as_ref().map(|b| {
        let kind = match &b.kind {
            BreakKind::NoTransition => "no_transition",
            BreakKind::BadLine(_) => "bad_line",
        };
        json!({"line": b.line, "kind": kind, "state": b.state, "event": b.event, "message": b.message()})
    });
    json!({"file": file, "machine": r.machine, "ok": r.broke.is_none(), "events": r.events, "state": r.state, "final": r.is_final, "break": broke})
}
