//! `tato view --diff <old> <new>`: what changed in the shape of a program, item by item, and
//! whether each change widens what the program may do. Bodies are never compared.

use crate::ast::*;
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// The program may now do more, or promises less: review it.
    Widens,
    Narrows,
    Neutral,
}

impl Class {
    pub fn as_str(self) -> &'static str {
        match self {
            Class::Widens => "widens",
            Class::Narrows => "narrows",
            Class::Neutral => "neutral",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Change {
    /// `fn price`, `machine Order`, `rule "no-net"`, `test "adds"`.
    pub item: String,
    /// `added`, `removed` or `changed`.
    pub op: &'static str,
    /// What changed: `effects +net`, `requires removed: x > 0`, ...
    pub detail: String,
    pub class: Class,
}

fn norm(src: &str, e: &Expr) -> String {
    src[e.span.start..e.span.end].split_whitespace().collect::<Vec<_>>().join(" ")
}

fn sig(f: &FnDecl) -> String {
    let ps: Vec<String> = f.params.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect();
    format!("({}) -> {}", ps.join(", "), f.ret)
}

fn set<T: Ord + Clone>(v: &[T]) -> BTreeSet<T> {
    v.iter().cloned().collect()
}

/// Added and removed elements, each in a stable order: the order they appear in their own list.
fn delta(old: &[String], new: &[String]) -> (Vec<String>, Vec<String>) {
    let (o, n) = (set(old), set(new));
    let mut seen = BTreeSet::new();
    let add = new.iter().filter(|x| !o.contains(*x) && seen.insert((*x).clone())).cloned().collect();
    let mut seen = BTreeSet::new();
    let rem = old.iter().filter(|x| !n.contains(*x) && seen.insert((*x).clone())).cloned().collect();
    (add, rem)
}

fn key(it: &Item) -> (u8, String) {
    match it {
        Item::Type(t) => (0, t.name.clone()),
        Item::Fn(f) => (1, f.name.clone()),
        Item::Machine(m) => (2, m.name.clone()),
        Item::Rule(r) => (3, r.name.clone()),
        Item::Test(t) => (4, t.name.clone()),
    }
}

fn label(it: &Item) -> String {
    match it {
        Item::Type(t) => format!("type {}", t.name),
        Item::Fn(f) => format!("{} {}", if f.tool { "tool" } else { "fn" }, f.name),
        Item::Machine(m) => format!("machine {}", m.name),
        Item::Rule(r) => format!("rule \"{}\"", r.name),
        Item::Test(t) => format!("test \"{}\"", t.name),
    }
}

fn type_shape(t: &TypeDecl) -> Vec<String> {
    match &t.body {
        TypeBody::Record(fs) => fs.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect(),
        TypeBody::Sum(vs) => vs
            .iter()
            .map(|v| {
                let f: Vec<String> = v.fields.iter().map(|t| t.to_string()).collect();
                if f.is_empty() {
                    v.name.clone()
                } else {
                    format!("{}({})", v.name, f.join(", "))
                }
            })
            .collect(),
    }
}

pub fn diff(old_src: &str, old: &[Item], new_src: &str, new: &[Item]) -> Vec<Change> {
    let mut out = vec![];
    let find = |items: &[Item], k: &(u8, String)| items.iter().position(|i| &key(i) == k);
    let (old_types, new_types) = (crate::schema::Types::new(old), crate::schema::Types::new(new));
    for it in new {
        let k = key(it);
        let Some(j) = find(old, &k) else {
            let class = match it {
                Item::Rule(_) => Class::Narrows,
                _ => Class::Neutral,
            };
            out.push(Change { item: label(it), op: "added", detail: String::new(), class });
            continue;
        };
        let prev = &old[j];
        let mut push = |detail: String, class: Class| out.push(Change { item: label(it), op: "changed", detail, class });
        match (prev, it) {
            (Item::Type(a), Item::Type(b)) => {
                let (add, rem) = delta(&type_shape(a), &type_shape(b));
                for x in rem {
                    push(format!("removed {}", x), Class::Neutral);
                }
                for x in add {
                    push(format!("added {}", x), Class::Neutral);
                }
            }
            (Item::Fn(a), Item::Fn(b)) => {
                if a.tool != b.tool {
                    push(if b.tool { "now a tool".into() } else { "no longer a tool".into() }, Class::Neutral);
                }
                if sig(a) != sig(b) {
                    push(format!("signature {} => {}", sig(a), sig(b)), Class::Neutral);
                }
                let (add, rem) = delta(&a.declared_effects(), &b.declared_effects());
                for e in add {
                    push(format!("effect added: {}", e), Class::Widens);
                }
                for e in rem {
                    push(format!("effect removed: {}", e), Class::Narrows);
                }
                for (name, x, y) in [("requires", &a.requires, &b.requires), ("ensures", &a.ensures, &b.ensures)] {
                    let xs: Vec<String> = x.iter().map(|e| norm(old_src, e)).collect();
                    let ys: Vec<String> = y.iter().map(|e| norm(new_src, e)).collect();
                    let (add, rem) = delta(&xs, &ys);
                    for e in rem {
                        push(format!("{} removed: {}", name, e), Class::Widens);
                    }
                    for e in add {
                        push(format!("{} added: {}", name, e), Class::Narrows);
                    }
                }
                if a.tool && b.tool {
                    let (da, db) = (old_types.tool_descriptor(a), new_types.tool_descriptor(b));
                    if da["inputSchema"] != db["inputSchema"] {
                        // Fewer or retyped parameters accept more than before; a new parameter accepts less.
                        let ps = |f: &FnDecl| f.params.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect::<Vec<_>>();
                        let (add, rem) = delta(&ps(a), &ps(b));
                        let class = if rem.is_empty() && !add.is_empty() { Class::Narrows } else { Class::Widens };
                        push("input schema changed".into(), class);
                    }
                    if da["outputSchema"] != db["outputSchema"] {
                        push("output schema changed".into(), Class::Neutral);
                    }
                }
            }
            (Item::Machine(a), Item::Machine(b)) => {
                let names = |v: &[(String, crate::diag::Span)]| v.iter().map(|s| s.0.clone()).collect::<Vec<_>>();
                let (add, rem) = delta(&names(&a.states), &names(&b.states));
                for s in rem {
                    push(format!("state removed: {}", s), Class::Neutral);
                }
                for s in add {
                    push(format!("state added: {}", s), Class::Neutral);
                }
                if a.initial.0 != b.initial.0 {
                    push(format!("initial {} => {}", a.initial.0, b.initial.0), Class::Neutral);
                }
                let (add, rem) = delta(&names(&a.finals), &names(&b.finals));
                for s in rem {
                    push(format!("final removed: {}", s), Class::Neutral);
                }
                for s in add {
                    push(format!("final added: {}", s), Class::Neutral);
                }
                let tr = |m: &Machine| m.trans.iter().map(|t| format!("{}: {} -> {}", t.event, t.from.0, t.to.0)).collect::<Vec<_>>();
                let (add, rem) = delta(&tr(a), &tr(b));
                for t in rem {
                    push(format!("transition removed: {}", t), Class::Narrows);
                }
                for t in add {
                    push(format!("transition added: {}", t), Class::Widens);
                }
                let nv = |m: &Machine| m.nevers.iter().map(|n| format!("{} ~> {}", n.from.0, n.to.0)).collect::<Vec<_>>();
                let (add, rem) = delta(&nv(a), &nv(b));
                for n in rem {
                    push(format!("never removed: {}", n), Class::Widens);
                }
                for n in add {
                    push(format!("never added: {}", n), Class::Narrows);
                }
            }
            (Item::Rule(a), Item::Rule(b)) if a.effect.0 != b.effect.0 || a.glob != b.glob => {
                let show = |r: &Rule| format!("forbid effect {} in \"{}\"", r.effect.0, r.glob);
                push(format!("{} => {}", show(a), show(b)), Class::Widens);
            }
            _ => {}
        }
    }
    for it in old {
        if find(new, &key(it)).is_none() {
            let class = match it {
                Item::Rule(_) | Item::Test(_) => Class::Widens,
                _ => Class::Neutral,
            };
            out.push(Change { item: label(it), op: "removed", detail: String::new(), class });
        }
    }
    out
}

pub fn widens(changes: &[Change]) -> bool {
    changes.iter().any(|c| c.class == Class::Widens)
}

pub fn render_text(changes: &[Change]) -> String {
    let mut out = String::new();
    for c in changes {
        let sign = match c.op {
            "added" => "+",
            "removed" => "-",
            _ => "~",
        };
        let detail = if c.detail.is_empty() { String::new() } else { format!(": {}", c.detail) };
        out.push_str(&format!("{} {}{}  [{}]\n", sign, c.item, detail, c.class.as_str()));
    }
    out
}

pub fn render_json(changes: &[Change]) -> String {
    let cs: Vec<Value> = changes.iter().map(|c| json!({"item": c.item, "change": c.op, "detail": c.detail, "class": c.class.as_str()})).collect();
    format!("{}\n", serde_json::to_string_pretty(&json!({"widens": widens(changes), "changes": cs})).unwrap())
}
