//! `tato guard`: a policy gate between an agent and the MCP server whose tools it calls.
//!
//! The policy is an ordinary tato file. Its `machine`s are the session protocol: a `tools/call` for a tool named like
//! one of a machine's events is a call of that event, and it is refused unless the machine has a transition for that
//! event out of its current state. Its `tool` items are argument limits: a call to a tool of the same name is decoded
//! into the policy tool's parameters and run with contracts on, and a failed `requires` refuses it. Everything the
//! policy does not mention is forwarded unchanged. A refusal is answered with `isError: true` and never reaches the
//! upstream. Every decision is one JSON line on the log.

use crate::diag::render_human;
use crate::{ast, call_tool, tools, ToolResult};
use serde_json::{json, Value as Json};
use std::io::{self, BufRead, Write};

/// Why a call was refused.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    /// `transition`: the session machine has no such step from here. `contract`: a `requires` of the policy failed.
    /// `input`: the arguments do not fit the policy tool's parameters. `policy`: the policy tool returned `Err`.
    /// `protocol`: the `tools/call` itself is malformed.
    pub kind: &'static str,
    pub message: String,
    /// The `requires` clause that failed, or the `never` line the call would have broken.
    pub contract: Option<String>,
}

impl Refusal {
    fn to_json(&self) -> Json {
        let mut r = json!({"kind": self.kind, "message": self.message});
        if let Some(c) = &self.contract {
            r["contract"] = json!(c);
        }
        r
    }
}

/// The policy and where each of its machines is. One per session.
pub struct Guard<'a> {
    file: String,
    src: &'a str,
    items: &'a [ast::Item],
    machines: Vec<(&'a ast::Machine, String)>,
}

impl<'a> Guard<'a> {
    /// Assumes the policy checked clean.
    pub fn new(file: &str, src: &'a str, items: &'a [ast::Item]) -> Guard<'a> {
        let machines = items
            .iter()
            .filter_map(|it| match it {
                ast::Item::Machine(m) => Some((m, m.initial.0.clone())),
                _ => None,
            })
            .collect();
        Guard { file: file.to_string(), src, items, machines }
    }

    /// Each machine and its current state.
    pub fn state(&self) -> Json {
        Json::Object(self.machines.iter().map(|(m, s)| (m.name.clone(), json!(s))).collect())
    }

    /// Whether `tool` may be called now with `args`. Changes nothing.
    pub fn decide(&self, tool: &str, args: &Json) -> Result<(), Refusal> {
        for (m, state) in &self.machines {
            let steps: Vec<&ast::Trans> = m.trans.iter().filter(|t| t.event == tool).collect();
            if steps.is_empty() || steps.iter().any(|t| t.from.0 == *state) {
                continue;
            }
            let broken = m.nevers.iter().find(|n| n.from.0 == *state && steps.iter().any(|t| t.to.0 == n.to.0));
            let from: Vec<&str> = steps.iter().map(|t| t.from.0.as_str()).collect();
            return Err(Refusal {
                kind: "transition",
                message: format!("`{}` is not allowed in state `{}` of machine `{}`; it is only allowed in {}", tool, state, m.name, from.join(", ")),
                contract: broken.map(|n| format!("never {} ~> {}", n.from.0, n.to.0)),
            });
        }
        let Some(policy) = tools(self.items).find(|f| f.name == tool) else { return Ok(()) };
        let call = call_tool(self.src, self.items, policy, &args.to_string());
        match call.result {
            Ok(ToolResult::Ok(_)) => Ok(()),
            Ok(ToolResult::Err(e)) => {
                let why = e.as_str().map(str::to_string).unwrap_or_else(|| e.to_string());
                Err(Refusal { kind: "policy", message: format!("the policy for `{}` refused it: {}", tool, why), contract: None })
            }
            Err(d) => {
                let (kind, contract) = if d.code == "E0703" { ("input", None) } else { ("contract", Some(d.message.clone())) };
                Err(Refusal { kind, message: render_human(&d, &self.file, self.src), contract })
            }
        }
    }

    /// Move every machine that has `tool` as an event. Call after `decide` allowed it and the upstream took it.
    pub fn commit(&mut self, tool: &str) {
        for (m, state) in &mut self.machines {
            if let Some(t) = m.trans.iter().find(|t| t.event == tool && t.from.0 == *state) {
                *state = t.to.0.clone();
            }
        }
    }
}

/// Where the upstream is: a line in, a line out.
pub struct Upstream<R: BufRead, W: Write> {
    pub input: R,
    pub output: W,
}

/// Answers the client on `output`, forwards what the policy allows to `up`, until the client's input ends.
/// One message at a time: a request is answered before the next is read.
pub fn run<R: BufRead, W: Write>(
    guard: &mut Guard,
    mut input: impl BufRead,
    mut output: impl Write,
    up: &mut Upstream<R, W>,
    mut log: impl Write,
) -> io::Result<()> {
    let mut line = vec![];
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let msg: Json = match serde_json::from_slice(&line) {
            Ok(m) => m,
            Err(e) => {
                reply(&mut output, &error(Json::Null, -32700, format!("parse error: {}", e)))?;
                continue;
            }
        };
        let id = msg.get("id").cloned();
        let is_call = msg.get("method").and_then(Json::as_str) == Some("tools/call");
        let mut call = None;
        if let (true, Some(id)) = (is_call, &id) {
            let params = &msg["params"];
            let Some(name) = params["name"].as_str() else {
                let r = Refusal { kind: "protocol", message: "`params.name` must be the name of a tool".into(), contract: None };
                log_decision(&mut log, "", &guard.state(), Some(&r))?;
                reply(&mut output, &refused(id.clone(), "", &r))?;
                continue;
            };
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            if let Err(r) = guard.decide(name, &args) {
                log_decision(&mut log, name, &guard.state(), Some(&r))?;
                reply(&mut output, &refused(id.clone(), name, &r))?;
                continue;
            }
            log_decision(&mut log, name, &guard.state(), None)?;
            call = Some(name.to_string());
        }
        up.output.write_all(&line)?;
        if !line.ends_with(b"\n") {
            up.output.write_all(b"\n")?;
        }
        up.output.flush()?;
        // Only requests are answered; notifications and responses from the client are forwarded and forgotten.
        let (Some(id), true) = (id, msg.get("method").is_some()) else { continue };
        let answer = loop {
            let mut got = String::new();
            if up.input.read_line(&mut got)? == 0 {
                break error(id.clone(), -32603, "the upstream server closed its output".into());
            }
            let Ok(m) = serde_json::from_str::<Json>(&got) else { continue };
            if m.get("id") == Some(&id) && m.get("method").is_none() {
                break m;
            }
            // A notification, or a request the upstream makes of the client.
            reply(&mut output, &m)?;
        };
        if let Some(name) = call {
            if answer.get("error").is_none() && answer["result"]["isError"] != json!(true) {
                guard.commit(&name);
            }
        }
        reply(&mut output, &answer)?;
    }
}

fn reply(output: &mut impl Write, m: &Json) -> io::Result<()> {
    writeln!(output, "{}", m)?;
    output.flush()
}

fn error(id: Json, code: i64, message: String) -> Json {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn refused(id: Json, tool: &str, r: &Refusal) -> Json {
    let text = format!("tato guard refused `{}`: {}", tool, r.message);
    let result = json!({"content": [{"type": "text", "text": text}], "isError": true, "structuredContent": {"refused": true, "reason": r.to_json()}});
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn log_decision(log: &mut impl Write, tool: &str, state: &Json, refusal: Option<&Refusal>) -> io::Result<()> {
    let mut l = json!({"tool": tool, "state": state, "decision": if refusal.is_some() { "refuse" } else { "allow" }});
    if let Some(r) = refusal {
        l["reason"] = r.to_json();
    }
    writeln!(log, "{}", l)?;
    log.flush()
}
