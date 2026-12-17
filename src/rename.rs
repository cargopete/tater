//! `tato rename`: change a name where it is declared and wherever the checker resolves a use to it, and nowhere else.

use crate::ast::*;
use crate::check::{glob_match, references, reserved, RefKind};
use crate::diag::{Diag, Edit, Span};
use crate::lexer::{lex, Tok};
use std::collections::BTreeSet;
use std::fmt;

/// What is renamed. Names of one kind are unique, so the kind and the name say which declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Fn(String),
    /// A type or a machine.
    Type(String),
    /// A field of the named record type.
    Field(String, String),
    /// A variant or a machine state.
    Ctor(String),
}

impl Target {
    pub fn describe(&self) -> String {
        match self {
            Target::Fn(n) => format!("function `{}`", n),
            Target::Type(n) => format!("type `{}`", n),
            Target::Field(t, n) => format!("field `{}.{}`", t, n),
            Target::Ctor(n) => format!("variant or state `{}`", n),
        }
    }
    fn name(&self) -> &str {
        match self {
            Target::Fn(n) | Target::Type(n) | Target::Field(_, n) | Target::Ctor(n) => n,
        }
    }
}

/// Why nothing was renamed.
#[derive(Clone, Debug)]
pub enum Refused {
    /// The request does not make sense: the name is unknown, taken, or has the wrong case.
    Bad(String),
    /// A rule covers the fn before and not after, or the other way round; `--force` goes on.
    Rule(String),
    /// The renamed file does not check clean, so something was missed or the new name captures a use.
    Breaks(Vec<Diag>),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Refused::Bad(s) | Refused::Rule(s) => write!(f, "{}", s),
            Refused::Breaks(d) => write!(f, "the renamed file would have {} error(s), first: {} {}", d.len(), d[0].code, d[0].message),
        }
    }
}

#[derive(Debug)]
pub struct Renamed {
    pub src: String,
    pub target: Target,
    pub edits: usize,
}

fn upper_first(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_ascii_uppercase())
}

/// `price_total`, `Type`, `Type.field` or `Type.Variant`: which declaration is meant.
pub fn target(items: &[Item], spec: &str) -> Result<Target, Refused> {
    let bad = |s: String| Err(Refused::Bad(s));
    let has_type = |n: &str| items.iter().any(|i| matches!(i, Item::Type(t) if t.name == n) || matches!(i, Item::Machine(m) if m.name == n));
    let has_ctor = |n: &str| ctor_names(items).contains(n);
    let Some((q, n)) = spec.split_once('.') else {
        if !upper_first(spec) {
            if items.iter().any(|i| matches!(i, Item::Fn(f) if f.name == spec)) {
                return Ok(Target::Fn(spec.to_string()));
            }
            let owners: Vec<String> = records(items).filter(|(_, fs)| fs.iter().any(|f| f.name == spec)).map(|(t, _)| format!("{}.{}", t, spec)).collect();
            let hint = if owners.is_empty() { String::new() } else { format!("; a field is named with its type: {}", owners.join(" or ")) };
            return bad(format!("no function `{}`{}", spec, hint));
        }
        return match (has_type(spec), has_ctor(spec)) {
            (true, true) => bad(format!("`{}` is both a type and a variant or state; write `{}.{}` for the variant or state", spec, spec, spec)),
            (true, false) => Ok(Target::Type(spec.to_string())),
            (false, true) => Ok(Target::Ctor(spec.to_string())),
            (false, false) => bad(format!("no type, machine, variant or state `{}`", spec)),
        };
    };
    if upper_first(n) {
        let owns = items.iter().any(|i| match i {
            Item::Type(TypeDecl { name, body: TypeBody::Sum(vs), .. }) => name == q && vs.iter().any(|v| v.name == n),
            Item::Machine(m) => m.name == q && m.states.iter().any(|s| s.0 == n),
            _ => false,
        });
        return if owns { Ok(Target::Ctor(n.to_string())) } else { bad(format!("`{}` has no variant or state `{}`", q, n)) };
    }
    match records(items).find(|(t, _)| *t == q) {
        Some((_, fs)) if fs.iter().any(|f| f.name == n) => Ok(Target::Field(q.to_string(), n.to_string())),
        Some(_) => bad(format!("record `{}` has no field `{}`", q, n)),
        None => bad(format!("`{}` is not a record type", q)),
    }
}

fn records(items: &[Item]) -> impl Iterator<Item = (&str, &[Param])> {
    items.iter().filter_map(|i| match i {
        Item::Type(TypeDecl { name, body: TypeBody::Record(fs), .. }) => Some((name.as_str(), fs.as_slice())),
        _ => None,
    })
}

fn ctor_names(items: &[Item]) -> BTreeSet<&str> {
    let mut v = BTreeSet::new();
    for i in items {
        match i {
            Item::Type(TypeDecl { body: TypeBody::Sum(vs), .. }) => v.extend(vs.iter().map(|x| x.name.as_str())),
            Item::Machine(m) => v.extend(m.states.iter().map(|s| s.0.as_str())),
            _ => {}
        }
    }
    v
}

/// The reason `new` cannot be the name of a `t`, if there is one.
fn check_new(items: &[Item], t: &Target, new: &str) -> Result<(), String> {
    let upper = matches!(t, Target::Type(_) | Target::Ctor(_));
    let case = if upper { "UpperCamelCase without `_`" } else { "snake_case" };
    match lex(new).as_deref() {
        Ok([a, b]) if b.tok == Tok::Eof => match &a.tok {
            Tok::Ident(_) if !upper => {}
            Tok::UIdent(_) if upper => {}
            Tok::Kw(k) => return Err(format!("`{}` is a keyword", k)),
            _ => return Err(format!("`{}` has the wrong case: this name must be {}", new, case)),
        },
        _ => return Err(format!("`{}` is not a name: it must be {}", new, case)),
    }
    if new == t.name() {
        return Err(format!("`{}` already has that name", new));
    }
    let taken = match t {
        Target::Fn(_) => items.iter().any(|i| matches!(i, Item::Fn(f) if f.name == new)) || reserved(new),
        Target::Type(_) => {
            ["Int", "Bool", "Text", "Unit", "Option", "Result", "List"].contains(&new)
                || items.iter().any(|i| matches!(i, Item::Type(x) if x.name == new) || matches!(i, Item::Machine(m) if m.name == new))
        }
        Target::Ctor(_) => ["Some", "None", "Ok", "Err"].contains(&new) || ctor_names(items).contains(new),
        Target::Field(r, _) => records(items).any(|(n, fs)| n == r && fs.iter().any(|f| f.name == new)),
    };
    if taken {
        return Err(format!("`{}` is taken", new));
    }
    Ok(())
}

fn at(start: usize, name: &str) -> Span {
    Span::new(start, start + name.len())
}

/// Where `t` is declared, and the machine lines that name a state.
fn declared(items: &[Item], t: &Target) -> Vec<Span> {
    let mut v = vec![];
    for i in items {
        match (i, t) {
            (Item::Fn(f), Target::Fn(n)) if f.name == *n => v.push(f.name_span),
            (Item::Type(d), Target::Type(n)) if d.name == *n => v.push(d.name_span),
            (Item::Machine(m), Target::Type(n)) if m.name == *n => v.push(m.name_span),
            (Item::Type(TypeDecl { name, body: TypeBody::Record(fs), .. }), Target::Field(r, n)) if name == r => {
                v.extend(fs.iter().filter(|f| f.name == *n).map(|f| at(f.span.start, n)));
            }
            (Item::Type(TypeDecl { body: TypeBody::Sum(vs), .. }), Target::Ctor(n)) => {
                v.extend(vs.iter().filter(|x| x.name == *n).map(|x| at(x.span.start, n)));
            }
            (Item::Machine(m), Target::Ctor(n)) => {
                let named = |p: &(String, Span)| (p.0 == *n).then_some(p.1);
                v.extend(m.states.iter().chain([&m.initial]).chain(&m.finals).filter_map(named));
                for x in &m.trans {
                    v.extend([&x.from, &x.to].into_iter().filter_map(named));
                }
                for x in &m.nevers {
                    v.extend([&x.from, &x.to].into_iter().filter_map(named));
                }
            }
            _ => {}
        }
    }
    v
}

/// The rules that cover `old` and not `new`, or `new` and not `old`.
fn rules_moved(items: &[Item], old: &str, new: &str) -> Option<String> {
    for i in items {
        let Item::Rule(r) = i else { continue };
        let (was, is) = (glob_match(&r.glob, old), glob_match(&r.glob, new));
        if was != is {
            let way = if was { "out of" } else { "into" };
            return Some(format!(
                "renaming `{}` to `{}` moves it {} rule \"{}\" (forbid effect {} in \"{}\"); rules match on names, so what is checked would change. Pass --force to rename anyway",
                old, new, way, r.name, r.effect.0, r.glob
            ));
        }
    }
    None
}

/// `src` with `spec` renamed to `new`, if that is safe. `force` allows a rename that moves a fn into or out of a rule.
/// The file must check clean, and so must the result, except for the rule errors that `force` accepts.
pub fn rename(src: &str, items: &[Item], spec: &str, new: &str, force: bool) -> Result<Renamed, Refused> {
    let t = target(items, spec)?;
    check_new(items, &t, new).map_err(Refused::Bad)?;
    if let (Target::Fn(old), false) = (&t, force) {
        if let Some(why) = rules_moved(items, old, new) {
            return Err(Refused::Rule(why));
        }
    }
    let mut spans = declared(items, &t);
    for r in references(src, items) {
        let hit = match (&t, &r.kind) {
            (Target::Fn(n), RefKind::Fn) | (Target::Type(n), RefKind::Type) | (Target::Ctor(n), RefKind::Ctor) => r.name == *n,
            (Target::Field(ty, n), RefKind::Field(of)) => r.name == *n && of == ty,
            _ => false,
        };
        if hit {
            spans.push(r.span);
        }
    }
    spans.sort_by_key(|s| (s.start, s.end));
    spans.dedup();
    let edits: Vec<Edit> = spans.iter().map(|s| Edit::replace(*s, new)).collect();
    let out = crate::fix::splice(src, &edits.iter().collect::<Vec<_>>());
    let left: Vec<Diag> = crate::check_source(&out).1.into_iter().filter(|d| !(force && d.code == "E0601")).collect();
    if !left.is_empty() {
        return Err(Refused::Breaks(left));
    }
    Ok(Renamed { src: out, target: t, edits: edits.len() })
}
