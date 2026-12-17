//! Applying fixes: a whole fix or none of it, never two that touch the same text, until nothing changes.

use crate::check_source;
use crate::diag::{Applicability, Diag, Edit, Fix, LineMap};
use std::collections::HashSet;

/// Fixes usually settle in one or two rounds. This is for the ones that would chase each other for ever.
const ROUNDS: usize = 32;

/// A fix that was applied, and where its diagnostic stood at the time.
#[derive(Clone, Debug)]
pub struct Applied {
    pub code: &'static str,
    pub title: String,
    pub applicability: Applicability,
    pub edits: usize,
    pub line: usize,
    pub col: usize,
}

/// Can both edits be made, whichever goes first?
pub fn independent(a: &Edit, b: &Edit) -> bool {
    let (x, y) = (a.span, b.span);
    if x.start == x.end && y.start == y.end && x.start == y.start {
        return a.insert == b.insert || a.insert.ends_with('\n') && b.insert.ends_with('\n');
    }
    x.end <= y.start || y.end <= x.start
}

/// Picks fixes in order, leaving out any that touch what an earlier one changes. Returns the new text and the picks.
pub fn apply(src: &str, fixes: &[&Fix]) -> (String, Vec<usize>) {
    let mut taken: Vec<usize> = vec![];
    for (i, f) in fixes.iter().enumerate() {
        // Two diagnostics may ask for the same thing; once will do.
        let again = taken.iter().any(|t| fixes[*t].edits == f.edits);
        if again || taken.iter().all(|t| fixes[*t].edits.iter().all(|a| f.edits.iter().all(|b| independent(a, b)))) {
            taken.push(i);
        }
    }
    let mut edits: Vec<&Edit> = vec![];
    for (n, t) in taken.iter().enumerate() {
        if !taken[..n].iter().any(|u| fixes[*u].edits == fixes[*t].edits) {
            edits.extend(&fixes[*t].edits);
        }
    }
    (splice(src, &edits), taken)
}

/// `src` with the edits made. They must not overlap; insertions at one place keep their order.
pub fn splice(src: &str, edits: &[&Edit]) -> String {
    let mut sorted = edits.to_vec();
    sorted.sort_by_key(|e| (e.span.start, e.span.end));
    let (mut out, mut pos) = (String::with_capacity(src.len()), 0);
    for e in sorted {
        out.push_str(&src[pos..e.span.start]);
        out.push_str(&e.insert);
        pos = e.span.end;
    }
    out.push_str(&src[pos..]);
    out
}

/// The best fix of `d` that may be applied at `level`.
pub fn best(d: &Diag, level: Applicability) -> Option<&Fix> {
    d.fixes.iter().find(|f| f.applicability == Applicability::Safe || level == Applicability::Suggested && f.applicability == Applicability::Suggested)
}

/// Applies the best fix of every diagnostic once.
pub fn once(src: &str, diags: &[Diag], level: Applicability) -> (String, Vec<Applied>) {
    once_granted(src, diags, level, &[])
}

fn once_granted(src: &str, diags: &[Diag], level: Applicability, grants: &[&str]) -> (String, Vec<Applied>) {
    let (who, fixes): (Vec<&Diag>, Vec<&Fix>) = diags
        .iter()
        .filter_map(|d| {
            Some((
                d,
                d.fixes
                    .iter()
                    .find(|f| f.applicability == Applicability::Grant && !f.effects.is_empty() && f.effects.iter().all(|e| grants.contains(&e.as_str())))
                    .or_else(|| best(d, level))?,
            ))
        })
        .unzip();
    let (out, taken) = apply(src, &fixes);
    let lm = LineMap::new(src);
    let log = taken.iter().map(|i| {
        let ((line, col), f) = (lm.line_col(who[*i].span.start), fixes[*i]);
        Applied { code: who[*i].code, title: f.title.clone(), applicability: f.applicability, edits: f.edits.len(), line, col }
    });
    (out, log.collect())
}

/// Applies fixes and checks again until nothing is left to apply.
pub fn fix(src: &str, level: Applicability) -> (String, Vec<Applied>) {
    fix_granted(src, level, &[])
}

pub fn fix_granted(src: &str, level: Applicability, grants: &[&str]) -> (String, Vec<Applied>) {
    let (mut cur, mut log, mut seen) = (src.to_string(), vec![], HashSet::new());
    for _ in 0..ROUNDS {
        seen.insert(cur.clone());
        let (next, applied) = once_granted(&cur, &check_source(&cur).1, level, grants);
        if applied.is_empty() || seen.contains(&next) {
            break;
        }
        log.extend(applied);
        cur = next;
    }
    (cur, log)
}

/// Recovery may combine edits, so enforce the capability boundary on the final fixes too.
pub(crate) fn classify(src: &str, items: Option<&[crate::ast::Item]>, diags: &mut [Diag]) {
    use crate::ast::Item;
    let mut headers = Vec::new();
    if items.is_none() {
        if let Ok(tokens) = crate::lexer::lex(src) {
            let mut start = None;
            for token in tokens {
                match token.tok {
                    crate::lexer::Tok::Kw("fn" | "tool") => start = Some(token.span.end),
                    crate::lexer::Tok::Kw("uses" | "requires" | "ensures") | crate::lexer::Tok::Punct("{") => {
                        if let Some(start) = start.take() {
                            headers.push(crate::diag::Span::new(start, token.span.start));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    for fix in diags.iter_mut().flat_map(|d| &mut d.fixes) {
        let mut signature = false;
        let mut sensitive = false;
        for edit in &fix.edits {
            signature |= headers.iter().any(|h| edit.span.start < h.end && edit.span.end > h.start);
            let removed = &src[edit.span.start..edit.span.end];
            let keywords = ["fn", "tool", "type", "machine", "rule", "test", "never", "requires", "ensures", "on"];
            sensitive |= keywords.iter().any(|k| removed.split_whitespace().any(|w| w == *k));
            sensitive |= keywords.contains(&edit.insert.trim());
            for item in items.into_iter().flatten() {
                let touches = |span: crate::diag::Span| edit.span.start < span.end && edit.span.end > span.start;
                sensitive |= match item {
                    Item::Rule(r) => touches(r.span),
                    Item::Test(t) => touches(t.span),
                    Item::Machine(m) => m.trans.iter().any(|t| touches(t.span)) || m.nevers.iter().any(|n| touches(n.span)),
                    Item::Fn(f) => f.requires.iter().chain(&f.ensures).any(|e| touches(e.span)),
                    _ => false,
                };
                if let Item::Fn(f) = item {
                    signature |=
                        std::iter::once(&f.ret).chain(f.params.iter().map(|p| &p.ty)).any(|t| edit.span.start < t.span.end && edit.span.end > t.span.start);
                    if let Some(u) = &f.uses {
                        if edit.span.start >= u.span.start && edit.span.start < u.span.end && !edit.insert.is_empty() {
                            for name in edit.insert.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|s| !s.is_empty() && *s != "uses") {
                                if !fix.effects.iter().any(|e| e == name) {
                                    fix.effects.push(name.to_string());
                                }
                            }
                        }
                    }
                }
            }
            if let Some((_, tail)) = edit.insert.split_once("uses {") {
                for name in tail.split('}').next().unwrap_or("").split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if !fix.effects.iter().any(|e| e == name) {
                        fix.effects.push(name.to_string());
                    }
                }
            }
        }
        if signature {
            fix.applicability = Applicability::Review;
        } else if !fix.effects.is_empty() {
            fix.applicability = Applicability::Grant;
        } else if sensitive && fix.applicability == Applicability::Safe {
            fix.applicability = Applicability::Suggested;
        }
    }
}
