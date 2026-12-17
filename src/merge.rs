//! `tato merge base ours theirs`: a three-way merge by item, not by line. Also a git merge driver.
//!
//! Each file is split into its top-level items (type, fn, tool, machine, rule, test), keyed by kind and name.
//! An item changed on one side takes that side; changed differently on both sides, it is a conflict that holds
//! only that item's two versions. The merged file is then checked, and refused if it does not.

use crate::ast::Item;
use std::collections::HashMap;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    /// Whatever comes before the first item.
    Header,
    Item(&'static str, String),
}

impl Key {
    fn label(&self) -> String {
        match self {
            Key::Header => "the file header".to_string(),
            Key::Item(k, n) => format!("{} `{}`", k, n),
        }
    }
}

/// A source file cut into items, in file order. Each text is trimmed of surrounding blank lines.
pub struct Parts {
    pub order: Vec<Key>,
    pub text: HashMap<Key, String>,
}

pub enum Outcome {
    /// Merged cleanly and the result checks.
    Clean(String),
    /// Merged cleanly but the result does not check; the text and the diagnostics rendered against it.
    Refused(String, Vec<crate::diag::Diag>),
    /// Items changed differently on both sides. The text holds conflict markers around those items only.
    Conflict(String, Vec<String>),
}

fn key_of(it: &Item) -> Key {
    match it {
        Item::Type(t) => Key::Item("type", t.name.clone()),
        Item::Fn(f) => Key::Item(if f.tool { "tool" } else { "fn" }, f.name.clone()),
        Item::Machine(m) => Key::Item("machine", m.name.clone()),
        Item::Rule(r) => Key::Item("rule", r.name.clone()),
        Item::Test(t) => Key::Item("test", t.name.clone()),
    }
}

fn starts_item(line: &str) -> bool {
    ["fn ", "tool ", "type ", "machine ", "rule ", "test "].iter().any(|k| line.starts_with(k))
}

fn is_comment(line: &str) -> bool {
    line.starts_with("//")
}

/// Split `src` into items. Errors when it does not parse or the cut does not line up with the parse.
pub fn split(src: &str) -> Result<Parts, String> {
    let items = crate::parser::parse(src).map_err(|d| format!("{} ({})", d.message, d.code))?;
    let lines: Vec<&str> = src.lines().collect();
    let mut starts: Vec<usize> = vec![];
    for (i, l) in lines.iter().enumerate() {
        if starts_item(l) {
            let mut s = i;
            while s > 0 && is_comment(lines[s - 1]) {
                s -= 1;
            }
            starts.push(s);
        }
    }
    if starts.len() != items.len() {
        return Err(format!("cannot tell where the {} items begin (found {} starts at column 0)", items.len(), starts.len()));
    }
    let mut order = vec![];
    let mut text = HashMap::new();
    let mut put = |k: Key, body: String, order: &mut Vec<Key>| -> Result<(), String> {
        if text.contains_key(&k) {
            return Err(format!("{} is defined twice", k.label()));
        }
        order.push(k.clone());
        text.insert(k, body);
        Ok(())
    };
    let cut = |a: usize, b: usize| lines[a..b].join("\n").trim().to_string();
    let first = starts.first().copied().unwrap_or(lines.len());
    if !cut(0, first).is_empty() {
        put(Key::Header, cut(0, first), &mut order)?;
    }
    for (n, it) in items.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(lines.len());
        put(key_of(it), cut(starts[n], end), &mut order)?;
    }
    Ok(Parts { order, text })
}

enum Take {
    Text(String),
    Drop,
    Conflict(String),
}

fn resolve(key: &Key, b: &Parts, o: &Parts, t: &Parts) -> Take {
    let (b, o, t) = (b.text.get(key), o.text.get(key), t.text.get(key));
    let pick = |x: Option<&String>| x.map(|s| Take::Text(s.clone())).unwrap_or(Take::Drop);
    if o == t || t == b {
        return pick(o);
    }
    if o == b {
        return pick(t);
    }
    let side = |x: Option<&String>| x.map(|s| format!("{}\n", s)).unwrap_or_default();
    Take::Conflict(format!("<<<<<<< ours\n{}=======\n{}>>>>>>> theirs", side(o), side(t)))
}

/// Merge three versions of a source file. `Err` when one of them does not parse.
pub fn merge(base: &str, ours: &str, theirs: &str) -> Result<Outcome, String> {
    let b = split(base).map_err(|e| format!("base: {}", e))?;
    let o = split(ours).map_err(|e| format!("ours: {}", e))?;
    let t = split(theirs).map_err(|e| format!("theirs: {}", e))?;
    let mut out: Vec<(Key, String)> = vec![];
    let mut conflicts = vec![];
    let mut add = |k: &Key, take: Take, out: &mut Vec<(Key, String)>, at: Option<usize>| {
        let s = match take {
            Take::Drop => return,
            Take::Text(s) => s,
            Take::Conflict(s) => {
                conflicts.push(k.label());
                s
            }
        };
        match at {
            Some(i) => out.insert(i, (k.clone(), s)),
            None => out.push((k.clone(), s)),
        }
    };
    for k in &o.order {
        add(k, resolve(k, &b, &o, &t), &mut out, None);
    }
    // Items only theirs has: after the item they follow in theirs, and after anything ours added there.
    for (n, k) in t.order.iter().enumerate() {
        if o.text.contains_key(k) {
            continue;
        }
        let mut at = 0;
        if let Some(p) = t.order[..n].iter().rev().find_map(|p| out.iter().position(|(q, _)| q == p)) {
            at = p + 1;
            while at < out.len() && !t.text.contains_key(&out[at].0) && !b.text.contains_key(&out[at].0) {
                at += 1;
            }
        }
        add(k, resolve(k, &b, &o, &t), &mut out, Some(at));
    }
    let text = format!("{}\n", out.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>().join("\n\n"));
    if !conflicts.is_empty() {
        return Ok(Outcome::Conflict(text, conflicts));
    }
    let diags = crate::check_source(&text).1;
    Ok(if diags.is_empty() { Outcome::Clean(text) } else { Outcome::Refused(text, diags) })
}
