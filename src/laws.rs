//! Laws: guarantees stated in a second file that a human owns (`tato check prog.tato --laws laws.tato`).
//!
//! The program and the laws live in one string, the program first, so every span means the same thing in both
//! and the interpreter can quote either. The laws are added to the program as if it had stated them itself:
//! an `ensures` or `requires` on a fn, a `never` on a machine, a `rule`. The program cannot take them away,
//! because they are not in its text, and a law about something the program no longer has is an error (E0801,
//! E0802), so deleting the thing does not get past it.

use crate::ast::{Item, Law, LawBody};
use crate::check::glob_match;
use crate::diag::{Applicability, Diag, Span};

pub struct Lawful {
    /// The program, a newline, then the laws.
    pub src: String,
    /// Where the laws start in `src`.
    pub base: usize,
    /// The program with the laws added; `None` if the program does not parse.
    pub items: Option<Vec<Item>>,
    pub diags: Vec<Diag>,
    /// Each contract a law added: its span, the law's name, the fn's name and where it is declared.
    clauses: Vec<(Span, String, String, Span)>,
}

impl Lawful {
    /// For a failure at run time: say which law it broke and where the fn it constrains is.
    pub fn annotate(&self, mut d: Diag) -> Diag {
        if let Some((_, law, f, at)) = self.clauses.iter().find(|(s, ..)| s.start <= d.span.start && d.span.end <= s.end) {
            d.message = format!("{} (law \"{}\")", d.message, law);
            d.notes.push((format!("fn `{}` breaks it; declared here", f), *at));
        }
        d
    }
}

pub fn check(src: &str, laws_src: &str) -> Lawful {
    let base = src.len() + 1;
    let whole = format!("{}\n{}", src, laws_src);
    let mut out = Lawful { src: whole, base, items: None, diags: vec![], clauses: vec![] };
    let (items, mut diags) = crate::check_source(src);
    out.items = items.clone();
    let laws = match crate::parser::parse_laws(&out.src, base) {
        Ok(l) => l,
        Err(d) => {
            diags.push(d);
            out.diags = out.clean(diags);
            return out;
        }
    };
    let Some(items) = items else {
        out.diags = diags;
        return out;
    };
    let mut merged = items.clone();
    let mut unresolved = vec![];
    for law in &laws {
        out.add(law, &mut merged, &mut unresolved);
    }
    let program_ok = diags.is_empty();
    diags.extend(unresolved.iter().cloned());
    // A program that does not check cannot be held to its laws yet, so its own errors come first.
    if program_ok && unresolved.is_empty() {
        let found = crate::check::check(&out.src, &merged);
        diags.extend(found.into_iter().map(|mut d| {
            for f in &mut d.fixes {
                f.applicability = Applicability::Suggested;
            }
            d
        }));
        out.items = Some(merged);
    }
    crate::diag::sort_diags(&mut diags);
    out.diags = out.clean(diags);
    out
}

impl Lawful {
    /// A fix may not edit the laws.
    fn clean(&self, mut diags: Vec<Diag>) -> Vec<Diag> {
        for d in &mut diags {
            d.fixes.retain(|f| f.edits.iter().all(|e| e.span.end < self.base));
        }
        diags
    }

    fn add(&mut self, law: &Law, items: &mut Vec<Item>, bad: &mut Vec<Diag>) {
        let missing = |what: String, hint: String| {
            Diag::new("E0801", law.span, format!("law \"{}\" is about {}, which the program does not have; {}", law.name, what, hint))
        };
        match &law.body {
            LawBody::Ensures((f, fs), e) | LawBody::Requires((f, fs), e) => {
                let ensures = matches!(law.body, LawBody::Ensures(..));
                let names: Vec<String> = items.iter().filter_map(|i| if let Item::Fn(d) = i { Some(d.name.clone()) } else { None }).collect();
                let Some(d) = items.iter_mut().find_map(|i| match i {
                    Item::Fn(d) if d.name == *f => Some(d),
                    _ => None,
                }) else {
                    let mut m = missing(format!("fn `{}`", f), format!("the fns are {}", list(&names)));
                    m.span = *fs;
                    bad.push(m);
                    return;
                };
                self.clauses.push((e.span, law.name.clone(), f.clone(), d.name_span));
                if ensures {
                    d.ensures.push(e.clone())
                } else {
                    d.requires.push(e.clone())
                }
            }
            LawBody::Never((m, ms), n) => {
                let machines: Vec<String> = items.iter().filter_map(|i| if let Item::Machine(d) = i { Some(d.name.clone()) } else { None }).collect();
                let Some(mach) = items.iter_mut().find_map(|i| match i {
                    Item::Machine(d) if d.name == *m => Some(d),
                    _ => None,
                }) else {
                    let mut d = missing(format!("machine `{}`", m), format!("the machines are {}", list(&machines)));
                    d.span = *ms;
                    bad.push(d);
                    return;
                };
                let states: Vec<String> = mach.states.iter().map(|s| s.0.clone()).collect();
                let mut ok = true;
                for (s, at) in [&n.from, &n.to] {
                    if !states.contains(s) {
                        let mut d = missing(format!("state `{}` of machine `{}`", s, m), format!("the states are {}", list(&states)));
                        d.span = *at;
                        d.notes.push((format!("machine `{}` is declared here", m), mach.name_span));
                        bad.push(d);
                        ok = false;
                    }
                }
                if ok {
                    mach.nevers.push(n.clone());
                }
            }
            LawBody::Forbid(r) => {
                let names: Vec<&str> = items.iter().filter_map(|i| if let Item::Fn(d) = i { Some(d.name.as_str()) } else { None }).collect();
                if !names.iter().any(|n| glob_match(&r.glob, n)) {
                    let mut d = Diag::new(
                        "E0802",
                        r.span,
                        format!("law \"{}\" forbids `{}` in \"{}\", but no fn of the program matches that", law.name, r.effect.0, r.glob),
                    );
                    d.message = format!("{}; the fns are {}", d.message, list(&names));
                    bad.push(d);
                    return;
                }
                items.push(Item::Rule(r.clone()));
            }
        }
    }
}

fn list<S: AsRef<str>>(names: &[S]) -> String {
    if names.is_empty() {
        return "none".into();
    }
    let mut v: Vec<&str> = names.iter().take(8).map(|s| s.as_ref()).collect();
    if names.len() > 8 {
        v.push("...");
    }
    v.join(", ")
}
