//! `tato diff`: what changed in meaning between two versions of a program, and what got looser.
//!
//! Items are matched by kind and name, so layout, order and doc comments never show. Each change is sorted:
//!
//! - **looser**: a guarantee went away. A contract, `never`, rule or test was removed, an effect was added
//!   to a signature, or a machine gained a transition.
//! - **tighter**: the opposite of each of those.
//! - **changed**: the meaning moved and only a prover could say which way. An edited condition lands here,
//!   as does a new body, signature, type, state set or glob.

use crate::ast::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Looser,
    Tighter,
    Changed,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Looser => "looser",
            Kind::Tighter => "tighter",
            Kind::Changed => "changed",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Change {
    pub kind: Kind,
    pub what: String,
}

#[derive(Clone, Debug)]
pub struct ItemDiff {
    /// `fn pay`, `machine Order`, `rule "x"`, `test "x"`, `type Money`.
    pub item: String,
    pub changes: Vec<Change>,
    /// Only for functions: who calls it. Direct callers, then those that reach it through another call.
    pub callers: Option<(Vec<String>, Vec<String>)>,
}

#[derive(Debug, Default)]
pub struct Diff {
    pub items: Vec<ItemDiff>,
}

impl Diff {
    pub fn count(&self, k: Kind) -> usize {
        self.items.iter().flat_map(|i| &i.changes).filter(|c| c.kind == k).count()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn to_json(&self) -> serde_json::Value {
        let items: Vec<serde_json::Value> = self
            .items
            .iter()
            .map(|i| {
                let changes: Vec<_> = i.changes.iter().map(|c| serde_json::json!({"kind": c.kind.as_str(), "what": c.what})).collect();
                let mut o = serde_json::json!({"item": i.item, "changes": changes});
                if let Some((d, ind)) = &i.callers {
                    o["callers"] = serde_json::json!({"direct": d, "indirect": ind});
                }
                o
            })
            .collect();
        serde_json::json!({
            "items": items,
            "summary": {"looser": self.count(Kind::Looser), "tighter": self.count(Kind::Tighter), "changed": self.count(Kind::Changed)},
        })
    }

    pub fn render(&self) -> String {
        if self.is_empty() {
            return "no changes in meaning\n".to_string();
        }
        let mut out = String::new();
        for i in &self.items {
            out.push_str(&format!("{}\n", i.item));
            for c in &i.changes {
                out.push_str(&format!("  {:<8}{}\n", c.kind.as_str(), c.what));
            }
            if let Some((d, ind)) = &i.callers {
                let list = |v: &[String]| if v.is_empty() { "none".to_string() } else { v.join(", ") };
                out.push_str(&format!("  callers {} (direct); {} (indirect)\n", list(d), list(ind)));
            }
        }
        out.push_str(&format!("{} looser, {} tighter, {} changed\n", self.count(Kind::Looser), self.count(Kind::Tighter), self.count(Kind::Changed)));
        out
    }
}

fn key(it: &Item) -> String {
    match it {
        Item::Type(t) => format!("type {}", t.name),
        Item::Fn(f) => format!("fn {}", f.name),
        Item::Machine(m) => format!("machine {}", m.name),
        Item::Rule(r) => format!("rule \"{}\"", r.name),
        Item::Test(t) => format!("test \"{}\"", t.name),
    }
}

fn by_key(items: &[Item]) -> BTreeMap<String, &Item> {
    items.iter().map(|i| (key(i), i)).collect()
}

/// An expression with no spans in it: two sources that differ only in layout print the same.
fn canon(e: &Expr) -> String {
    let list = |v: &[Expr]| v.iter().map(canon).collect::<Vec<_>>().join(", ");
    match &e.kind {
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Str(s) => format!("{:?}", s),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Unit => "()".into(),
        ExprKind::Var(v) | ExprKind::Upper(v) => v.clone(),
        ExprKind::Record(n, fs) => format!("{} {{ {} }}", n, fs.iter().map(|(k, v)| format!("{}: {}", k, canon(v))).collect::<Vec<_>>().join(", ")),
        ExprKind::Field(b, f) => format!("{}.{}", canon(b), f),
        ExprKind::Call(f, a) => format!("{}({})", canon(f), list(a)),
        ExprKind::Try(x) => format!("({})?", canon(x)),
        ExprKind::Unary(op, x) => format!("({}{})", if *op == UnOp::Not { "!" } else { "-" }, canon(x)),
        ExprKind::Binary(op, a, b) => format!("({} {} {})", canon(a), op.as_str(), canon(b)),
        ExprKind::If(c, t, f) => format!("if {} {{ {} }} else {{ {} }}", canon(c), canon(t), canon(f)),
        ExprKind::Match(s, arms) => {
            let arms: Vec<String> = arms
                .iter()
                .map(|a| {
                    let p = match &a.pat {
                        Pattern::Wild(_) => "_".to_string(),
                        Pattern::Ctor(n, bs, _) => format!("{}({})", n, bs.join(", ")),
                    };
                    format!("{} => {}", p, canon(&a.body))
                })
                .collect();
            format!("match {} {{ {} }}", canon(s), arms.join(", "))
        }
        ExprKind::Block(stmts, tail) => {
            let mut s: Vec<String> = stmts
                .iter()
                .map(|st| match st {
                    Stmt::Let(n, t, x, _) => format!("let {}{} = {}", n, t.as_ref().map(|t| format!(": {}", t)).unwrap_or_default(), canon(x)),
                    Stmt::Expr(x) => canon(x),
                })
                .collect();
            s.push(canon(tail));
            format!("{{ {} }}", s.join("; "))
        }
        ExprKind::List(v) => format!("[{}]", list(v)),
    }
}

fn walk_calls(e: &Expr, out: &mut BTreeSet<String>) {
    match &e.kind {
        ExprKind::Call(f, a) => {
            if let ExprKind::Var(n) = &f.kind {
                out.insert(n.clone());
            }
            walk_calls(f, out);
            a.iter().for_each(|x| walk_calls(x, out));
        }
        ExprKind::Record(_, fs) => fs.iter().for_each(|(_, x)| walk_calls(x, out)),
        ExprKind::Field(b, _) | ExprKind::Try(b) | ExprKind::Unary(_, b) => walk_calls(b, out),
        ExprKind::Binary(_, a, b) => {
            walk_calls(a, out);
            walk_calls(b, out);
        }
        ExprKind::If(c, t, f) => {
            walk_calls(c, out);
            walk_calls(t, out);
            walk_calls(f, out);
        }
        ExprKind::Match(s, arms) => {
            walk_calls(s, out);
            arms.iter().for_each(|a| walk_calls(&a.body, out));
        }
        ExprKind::Block(stmts, tail) => {
            for s in stmts {
                match s {
                    Stmt::Let(_, _, x, _) | Stmt::Expr(x) => walk_calls(x, out),
                }
            }
            walk_calls(tail, out);
        }
        ExprKind::List(v) => v.iter().for_each(|x| walk_calls(x, out)),
        _ => {}
    }
}

/// callee name -> the functions and tests that call it directly.
fn callers_of(items: &[Item]) -> BTreeMap<String, BTreeSet<String>> {
    let fns: BTreeSet<&str> = items.iter().filter_map(|i| if let Item::Fn(f) = i { Some(f.name.as_str()) } else { None }).collect();
    let mut rev: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for it in items {
        let (who, exprs): (String, Vec<&Expr>) = match it {
            Item::Fn(f) => (f.name.clone(), f.requires.iter().chain(&f.ensures).chain(std::iter::once(&f.body)).collect()),
            Item::Test(t) => (format!("test \"{}\"", t.name), vec![&t.body]),
            _ => continue,
        };
        let mut called = BTreeSet::new();
        exprs.into_iter().for_each(|e| walk_calls(e, &mut called));
        for c in called.into_iter().filter(|c| fns.contains(c.as_str())) {
            rev.entry(c).or_default().insert(who.clone());
        }
    }
    rev
}

fn callers(rev: &BTreeMap<String, BTreeSet<String>>, name: &str) -> (Vec<String>, Vec<String>) {
    let direct: BTreeSet<String> = rev.get(name).cloned().unwrap_or_default();
    let mut seen: BTreeSet<String> = direct.clone();
    seen.insert(name.to_string());
    let mut queue: Vec<String> = direct.iter().cloned().collect();
    let mut indirect = BTreeSet::new();
    while let Some(c) = queue.pop() {
        for up in rev.get(&c).into_iter().flatten() {
            if seen.insert(up.clone()) {
                indirect.insert(up.clone());
                queue.push(up.clone());
            }
        }
    }
    (direct.into_iter().collect(), indirect.into_iter().collect())
}

fn push(v: &mut Vec<Change>, kind: Kind, what: String) {
    v.push(Change { kind, what });
}

/// Set difference of two string collections, in order: (only in old, only in new).
fn set_diff(old: Vec<String>, new: Vec<String>) -> (Vec<String>, Vec<String>) {
    let (o, n): (BTreeSet<String>, BTreeSet<String>) = (old.into_iter().collect(), new.into_iter().collect());
    (o.difference(&n).cloned().collect(), n.difference(&o).cloned().collect())
}

/// Conditions that left and arrived. Pairs are edits, so they are `changed`; what is left over was removed
/// (`removed_kind`) or added (`added_kind`). Removing a condition always loosens, adding one always tightens.
fn conditions(out: &mut Vec<Change>, label: &str, old: Vec<String>, new: Vec<String>) {
    let (gone, came) = set_diff(old, new);
    let paired = gone.len().min(came.len());
    for (g, c) in gone.iter().zip(&came) {
        push(out, Kind::Changed, format!("{} edited: `{}` -> `{}`", label, g, c));
    }
    for g in &gone[paired..] {
        push(out, Kind::Looser, format!("{} removed: `{}`", label, g));
    }
    for c in &came[paired..] {
        push(out, Kind::Tighter, format!("{} added: `{}`", label, c));
    }
}

fn sig(f: &FnDecl) -> String {
    let ps: Vec<String> = f.params.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect();
    format!("{}({}) -> {}", if f.tool { "tool" } else { "fn" }, ps.join(", "), f.ret)
}

fn diff_fn(a: &FnDecl, b: &FnDecl) -> Vec<Change> {
    let mut out = vec![];
    if sig(a) != sig(b) {
        push(&mut out, Kind::Changed, format!("signature: `{}` -> `{}`", sig(a), sig(b)));
    }
    let (gone, came) = set_diff(a.declared_effects(), b.declared_effects());
    for e in came {
        push(&mut out, Kind::Looser, format!("effect added: {}", e));
    }
    for e in gone {
        push(&mut out, Kind::Tighter, format!("effect removed: {}", e));
    }
    let c = |v: &[Expr]| v.iter().map(canon).collect::<Vec<_>>();
    conditions(&mut out, "requires", c(&a.requires), c(&b.requires));
    conditions(&mut out, "ensures", c(&a.ensures), c(&b.ensures));
    if canon(&a.body) != canon(&b.body) {
        push(&mut out, Kind::Changed, "body".to_string());
    }
    out
}

fn diff_machine(a: &Machine, b: &Machine) -> Vec<Change> {
    let mut out = vec![];
    let names = |v: &[(String, crate::diag::Span)]| v.iter().map(|s| s.0.clone()).collect::<Vec<_>>();
    let (gone, came) = set_diff(names(&a.states), names(&b.states));
    for s in came {
        push(&mut out, Kind::Changed, format!("state added: {}", s));
    }
    for s in gone {
        push(&mut out, Kind::Changed, format!("state removed: {}", s));
    }
    if a.initial.0 != b.initial.0 {
        push(&mut out, Kind::Changed, format!("initial: {} -> {}", a.initial.0, b.initial.0));
    }
    let (gone, came) = set_diff(names(&a.finals), names(&b.finals));
    for s in came {
        push(&mut out, Kind::Changed, format!("final state added: {}", s));
    }
    for s in gone {
        push(&mut out, Kind::Changed, format!("final state removed: {}", s));
    }
    let tr = |m: &Machine| m.trans.iter().map(|t| format!("on {}: {} -> {}", t.event, t.from.0, t.to.0)).collect::<Vec<_>>();
    let (gone, came) = set_diff(tr(a), tr(b));
    for t in came {
        push(&mut out, Kind::Looser, format!("transition added: {}", t));
    }
    for t in gone {
        push(&mut out, Kind::Tighter, format!("transition removed: {}", t));
    }
    let nv = |m: &Machine| m.nevers.iter().map(|n| format!("never {} ~> {}", n.from.0, n.to.0)).collect::<Vec<_>>();
    let (gone, came) = set_diff(nv(a), nv(b));
    for n in gone {
        push(&mut out, Kind::Looser, format!("removed: {}", n));
    }
    for n in came {
        push(&mut out, Kind::Tighter, format!("added: {}", n));
    }
    out
}

fn type_str(t: &TypeDecl) -> String {
    match &t.body {
        TypeBody::Record(fs) => format!("{{ {} }}", fs.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect::<Vec<_>>().join(", ")),
        TypeBody::Sum(vs) => vs
            .iter()
            .map(|v| {
                if v.fields.is_empty() {
                    v.name.clone()
                } else {
                    format!("{}({})", v.name, v.fields.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(", "))
                }
            })
            .collect::<Vec<_>>()
            .join(" | "),
    }
}

/// Changes to one item present in both versions.
fn diff_pair(a: &Item, b: &Item) -> Vec<Change> {
    match (a, b) {
        (Item::Fn(a), Item::Fn(b)) => diff_fn(a, b),
        (Item::Machine(a), Item::Machine(b)) => diff_machine(a, b),
        (Item::Type(a), Item::Type(b)) if type_str(a) != type_str(b) => {
            vec![Change { kind: Kind::Changed, what: format!("`{}` -> `{}`", type_str(a), type_str(b)) }]
        }
        (Item::Rule(a), Item::Rule(b)) if (&a.effect.0, &a.glob) != (&b.effect.0, &b.glob) => {
            vec![Change {
                kind: Kind::Changed,
                what: format!("forbid effect {} in \"{}\" -> forbid effect {} in \"{}\"", a.effect.0, a.glob, b.effect.0, b.glob),
            }]
        }
        (Item::Test(a), Item::Test(b)) if canon(&a.body) != canon(&b.body) => vec![Change { kind: Kind::Changed, what: "body".to_string() }],
        _ => vec![],
    }
}

/// A whole item that only one side has.
fn lone(it: &Item, added: bool) -> Change {
    let (kind, verb) = match (it, added) {
        (Item::Rule(_) | Item::Test(_), true) => (Kind::Tighter, "added"),
        (Item::Rule(_) | Item::Test(_), false) => (Kind::Looser, "removed"),
        (_, true) => (Kind::Changed, "added"),
        (_, false) => (Kind::Changed, "removed"),
    };
    let mut what = verb.to_string();
    if let Item::Fn(f) = it {
        // A function that took its contracts with it, or arrived without any, says so in the line.
        what = format!("{} (`{}`, {} requires, {} ensures)", verb, sig(f), f.requires.len(), f.ensures.len());
    }
    Change { kind, what }
}

/// Compare two checked programs.
pub fn diff(old: &[Item], new: &[Item]) -> Diff {
    let (o, n) = (by_key(old), by_key(new));
    let (rev_old, rev_new) = (callers_of(old), callers_of(new));
    let mut found: Vec<ItemDiff> = vec![];
    let keys: BTreeSet<&String> = o.keys().chain(n.keys()).collect();
    for k in keys {
        let changes = match (o.get(k), n.get(k)) {
            (Some(a), Some(b)) => diff_pair(a, b),
            (Some(a), None) => vec![lone(a, false)],
            (None, Some(b)) => vec![lone(b, true)],
            (None, None) => unreachable!(),
        };
        if changes.is_empty() {
            continue;
        }
        let callers = k.strip_prefix("fn ").map(|name| callers(if n.contains_key(k) { &rev_new } else { &rev_old }, name));
        found.push(ItemDiff { item: k.clone(), changes, callers });
    }
    // Loosening first, then by item name.
    let worst = |i: &ItemDiff| i.changes.iter().map(|c| c.kind).min().unwrap();
    found.sort_by(|a, b| worst(a).cmp(&worst(b)).then(a.item.cmp(&b.item)));
    for i in &mut found {
        i.changes.sort_by_key(|c| c.kind);
    }
    Diff { items: found }
}
