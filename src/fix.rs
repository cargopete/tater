//! Applying fixes: a whole fix or none of it, never two that touch the same text, until nothing changes.

use crate::check_source_at;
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
    d.fixes.iter().find(|f| level == Applicability::Suggested || f.applicability == Applicability::Safe)
}

/// Applies the best fix of every diagnostic once.
pub fn once(src: &str, diags: &[Diag], level: Applicability) -> (String, Vec<Applied>) {
    let (who, fixes): (Vec<&Diag>, Vec<&Fix>) = diags.iter().filter_map(|d| Some((d, best(d, level)?))).unzip();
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
    fix_at(src, level, None)
}

pub fn fix_at(src: &str, level: Applicability, today: Option<&str>) -> (String, Vec<Applied>) {
    let (mut cur, mut log, mut seen) = (src.to_string(), vec![], HashSet::new());
    for _ in 0..ROUNDS {
        seen.insert(cur.clone());
        let (next, applied) = once(&cur, &check_source_at(&cur, today).1, level);
        if applied.is_empty() || seen.contains(&next) {
            break;
        }
        log.extend(applied);
        cur = next;
    }
    (cur, log)
}
