//! Versioned content identities and disposable successful body-check cache.
use crate::{ast::*, diag::Span};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const VERSION: &str = "tato-check-v1";

fn normalize(v: &mut Value, spans: &mut Vec<Span>) {
    match v {
        Value::Object(m) if m.len() == 2 && m.contains_key("start") && m.contains_key("end") => {
            spans.push(serde_json::from_value(v.clone()).unwrap());
            *v = Value::Null;
        }
        Value::Object(m) => {
            m.remove("doc");
            for v in m.values_mut() {
                normalize(v, spans);
            }
        }
        Value::Array(a) => {
            for v in a {
                normalize(v, spans);
            }
        }
        _ => {}
    }
}

pub(crate) fn normalized(item: &Item) -> (Value, Vec<Span>) {
    let mut v = serde_json::to_value(item).unwrap();
    let mut spans = vec![];
    normalize(&mut v, &mut spans);
    (v, spans)
}

fn references(e: &Expr, locals: &mut Vec<String>, out: &mut BTreeSet<String>) {
    match &e.kind {
        ExprKind::Var(n) if !locals.contains(n) => {
            out.insert(n.clone());
        }
        ExprKind::Record(_, fields) => {
            for (_, e) in fields {
                references(e, locals, out);
            }
        }
        ExprKind::Field(e, _) | ExprKind::Try(e) | ExprKind::Unary(_, e) => references(e, locals, out),
        ExprKind::Call(e, args) => {
            references(e, locals, out);
            for e in args {
                references(e, locals, out);
            }
        }
        ExprKind::Binary(_, a, b) => {
            references(a, locals, out);
            references(b, locals, out);
        }
        ExprKind::If(a, b, c) => {
            references(a, locals, out);
            references(b, locals, out);
            references(c, locals, out);
        }
        ExprKind::Match(e, arms) => {
            references(e, locals, out);
            for arm in arms {
                let len = locals.len();
                if let Pattern::Ctor(_, names, _) = &arm.pat {
                    locals.extend(names.iter().cloned());
                }
                references(&arm.body, locals, out);
                locals.truncate(len);
            }
        }
        ExprKind::Block(stmts, tail) => {
            let len = locals.len();
            for stmt in stmts {
                match stmt {
                    Stmt::Let(n, _, e, _) => {
                        references(e, locals, out);
                        locals.push(n.clone());
                    }
                    Stmt::Expr(e) => references(e, locals, out),
                }
            }
            references(tail, locals, out);
            locals.truncate(len);
        }
        ExprKind::List(es) => {
            for e in es {
                references(e, locals, out);
            }
        }
        _ => {}
    }
}

pub fn name(item: &Item) -> &str {
    match item {
        Item::Fn(x) => &x.name,
        Item::Type(x) => &x.name,
        Item::Machine(x) => &x.name,
        Item::Rule(x) => &x.name,
        Item::Test(x) => &x.name,
    }
}

/// Includes the reachable declarations, so recursive groups have finite identities.
pub fn hashes(items: &[Item]) -> Vec<String> {
    let values: Vec<_> = items.iter().map(|i| normalized(i).0).collect();
    let mut names: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, item) in items.iter().enumerate() {
        names.entry(name(item).to_owned()).or_default().push(i);
    }
    let globals: Vec<_> = items.iter().enumerate().filter(|(_, i)| !matches!(i, Item::Fn(_) | Item::Test(_))).map(|(i, _)| i).collect();
    let deps: Vec<Vec<usize>> = items
        .iter()
        .map(|item| {
            let mut words = BTreeSet::from([name(item).to_owned()]);
            match item {
                Item::Fn(f) => {
                    let mut locals: Vec<_> = f.params.iter().map(|p| p.name.clone()).collect();
                    references(&f.body, &mut locals, &mut words);
                    for e in &f.requires {
                        references(e, &mut locals, &mut words);
                    }
                    locals.push("result".into());
                    for e in &f.ensures {
                        references(e, &mut locals, &mut words);
                    }
                }
                Item::Test(t) => references(&t.body, &mut vec![], &mut words),
                _ => {}
            }
            words.iter().filter_map(|s| names.get(s)).flatten().copied().chain(globals.iter().copied()).collect()
        })
        .collect();
    // Condense recursion before hashing; copying each transitive closure is quadratic.
    let mut seen = vec![false; items.len()];
    let mut order = vec![];
    for root in 0..items.len() {
        let mut stack = vec![(root, false)];
        while let Some((i, done)) = stack.pop() {
            if done {
                order.push(i);
            } else if !seen[i] {
                seen[i] = true;
                stack.push((i, true));
                stack.extend(deps[i].iter().map(|&j| (j, false)));
            }
        }
    }
    let mut reverse = vec![vec![]; items.len()];
    for (i, ds) in deps.iter().enumerate() {
        for &j in ds {
            reverse[j].push(i);
        }
    }
    let mut group = vec![usize::MAX; items.len()];
    let mut groups = vec![];
    for &root in order.iter().rev() {
        if group[root] != usize::MAX {
            continue;
        }
        let id = groups.len();
        let mut members = vec![];
        let mut stack = vec![root];
        while let Some(i) = stack.pop() {
            if group[i] != usize::MAX {
                continue;
            }
            group[i] = id;
            members.push(i);
            stack.extend(&reverse[i]);
        }
        groups.push(members);
    }
    let mut digests = vec![String::new(); groups.len()];
    for id in (0..groups.len()).rev() {
        let mut bodies: Vec<_> = groups[id].iter().map(|&i| values[i].to_string()).collect();
        bodies.sort();
        let dependencies: BTreeSet<_> =
            groups[id].iter().flat_map(|&i| deps[i].iter()).filter(|&&j| group[j] != id).map(|&j| digests[group[j]].clone()).collect();
        let bytes = serde_json::to_vec(&(VERSION, bodies, dependencies)).unwrap();
        digests[id] = format!("{:x}", Sha256::digest(bytes));
    }
    values.iter().enumerate().map(|(i, v)| format!("{:x}", Sha256::digest(serde_json::to_vec(&(VERSION, v, &digests[group[i]])).unwrap()))).collect()
}

pub(crate) fn cache_dir() -> std::path::PathBuf {
    std::env::var_os("TATO_CACHE_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join("tato-cache")).join(VERSION)
}
