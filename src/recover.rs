//! What to report when something is wrong: every error, each with fixes that have been tried.
//!
//! Errors are mended one at a time in a copy: apply the best fix for the first error, look again, go on. So the parser
//! needs no recovery of its own, as it only ever has to find the first error. A fix is tried before it is offered. And
//! the fixes fit together: making the first one of every diagnostic, all at once, gives the mended copy.

use crate::check::check;
use crate::diag::{sort_diags, Applicability, Diag, Edit, Fix, Span};
use crate::fix::{independent, splice};
use crate::lexer::lex;
use crate::parser::{parse, parse_tokens};

/// Beyond this many syntax errors the file is not a tato program.
const MAX_ERRORS: usize = 100;
/// A fix that gets the parser this many words further has probably understood the error (as in yacc).
const CLEAR: usize = 3;
/// How many times fixing one error may uncover another before that line of repair is given up.
const MAX_CASCADE: usize = 8;
/// How much text to read again while trying fixes. After that the rest are offered untried.
const BUDGET: usize = 4_000_000;
const MAX_FIXES: usize = 3;

/// The source with fixes applied, able to say where in the source a piece of itself came from.
struct Patch<'a> {
    src: &'a str,
    /// Sorted and disjoint, in source positions, each with the diagnostic it belongs to.
    edits: Vec<(Edit, usize)>,
}

impl Patch<'_> {
    fn text(&self) -> String {
        splice(self.src, &self.edits.iter().map(|e| &e.0).collect::<Vec<_>>())
    }
    /// Where each edit's text now lies, and the edit.
    fn pieces(&self) -> Vec<(Span, usize)> {
        let mut shift = 0isize;
        let place = |(i, (e, _)): (usize, &(Edit, usize))| {
            let start = (e.span.start as isize + shift) as usize;
            shift += e.insert.len() as isize - (e.span.end - e.span.start) as isize;
            (Span::new(start, start + e.insert.len()), i)
        };
        self.edits.iter().enumerate().map(place).collect()
    }
    /// The source position of `at`, or the edit that wrote the text around it. At the seam of a deletion, `after`
    /// says which side is meant.
    fn origin(&self, at: usize, after: bool) -> Result<usize, usize> {
        let mut shift = 0isize;
        for (s, i) in self.pieces() {
            let e = &self.edits[i].0;
            if at < s.start || at == s.start && (s.start < s.end || !after) {
                break;
            }
            if at < s.end {
                return Err(i);
            }
            shift = e.span.end as isize - s.end as isize;
        }
        Ok((at as isize + shift) as usize)
    }
    fn span(&self, s: Span) -> Option<Span> {
        let (start, end) = (self.origin(s.start, s.start < s.end).ok()?, self.origin(s.end, false).ok()?);
        (start <= end).then(|| Span::new(start, end))
    }
    /// `fix` in source positions, unless it changes text that an earlier fix put there.
    fn fix(&self, fix: &Fix) -> Option<Fix> {
        let edits = fix.edits.iter().map(|e| Some(Edit { span: self.span(e.span)?, insert: e.insert.clone() })).collect::<Option<_>>()?;
        Some(Fix { edits, ..fix.clone() })
    }
    /// The diagnostic whose fix wrote the text at `at`, or the nearest text before it.
    fn owner(&self, at: usize) -> Option<usize> {
        let pieces = self.pieces();
        let i = pieces.iter().take_while(|(s, _)| s.start <= at).last().or(pieces.first())?.1;
        Some(self.edits[i].1)
    }
    /// Makes an edit given in positions of `text()`.
    fn edit(&mut self, e: &Edit, owner: usize) {
        let touched: Vec<(Span, usize)> =
            self.pieces().into_iter().filter(|(s, _)| s.start < e.span.end && e.span.start < s.end || s.start < e.span.start && e.span.end < s.end).collect();
        let new = match (touched.first(), touched.last()) {
            (Some((a, i)), Some((b, j))) => {
                let (first, last) = (self.edits[*i].clone(), self.edits[*j].clone());
                let (head, start) = match e.span.start > a.start {
                    true => (&first.0.insert[..e.span.start - a.start], first.0.span.start),
                    false => ("", self.origin(e.span.start, true).unwrap_or(first.0.span.start)),
                };
                let (tail, end) = match e.span.end < b.end {
                    true => (&last.0.insert[last.0.insert.len() - (b.end - e.span.end)..], last.0.span.end),
                    false => ("", self.origin(e.span.end, false).unwrap_or(last.0.span.end)),
                };
                let edit = Edit::replace(Span::new(start, end), format!("{}{}{}", head, e.insert, tail));
                self.edits.drain(*i..=*j);
                edit
            }
            _ => {
                let point = e.span.start == e.span.end;
                // An insertion at the end of earlier inserted text goes after it.
                let start = self.origin(e.span.start, !point).unwrap();
                Edit::replace(Span::new(start, if point { start } else { self.origin(e.span.end, false).unwrap() }), e.insert.clone())
            }
        };
        let at = match touched.first() {
            Some((_, i)) => *i,
            // An insertion at the seam of a deletion goes in front of it, as `origin` has it.
            None => {
                let before = |s: &Span| s.start < e.span.start || s.start == e.span.start && s.end == s.start && e.span.end > e.span.start;
                self.pieces().iter().take_while(|(s, _)| before(s)).count()
            }
        };
        self.edits.insert(at, (new, owner));
    }
    fn apply(&mut self, fix: &Fix, owner: usize) {
        let mut edits = fix.edits.clone();
        edits.sort_by_key(|e| (e.span.start, e.span.end));
        // Last first, so that the positions of the others still hold.
        for e in edits.iter().rev() {
            self.edit(e, owner);
        }
    }
}

struct Stop {
    /// The lexer stopped, so the parser has yet to look.
    lexical: bool,
    diag: Diag,
}

fn first_error(src: &str) -> Option<Stop> {
    match lex(src) {
        Err(diag) => Some(Stop { lexical: true, diag }),
        Ok(toks) => parse_tokens(src, toks).err().map(|diag| Stop { lexical: false, diag }),
    }
}

/// How many words `fix` moves the first error on by.
fn gain(src: &str, stop: &Stop, fix: &Fix) -> usize {
    let mut patch = Patch { src, edits: vec![] };
    patch.apply(fix, 0);
    let Some(next) = first_error(&patch.text()) else { return usize::MAX };
    if stop.lexical != next.lexical {
        return if stop.lexical { usize::MAX } else { 0 };
    }
    let (from, to) = (stop.diag.span.start, patch.origin(next.diag.span.start, true).unwrap_or_else(|i| patch.edits[i].0.span.start));
    let (mut words, mut inside) = (0, false);
    for c in src.get(from..to).unwrap_or("").chars() {
        let word = c.is_alphanumeric() || c == '_';
        words += (!c.is_whitespace() && !(word && inside)) as usize;
        inside = word;
    }
    words
}

/// How many errors a text has, leaving out those that `tato fix` would deal with.
fn errors(src: &str) -> usize {
    let safe = |d: &Diag| d.fixes.iter().any(|f| f.applicability == Applicability::Safe);
    parse(src).map_or(usize::MAX, |items| check(src, &items).iter().filter(|d| !safe(d)).count())
}

/// A safe fix is safe because there is only one way to read what was written, so it stands alone, and a fix with a
/// better one before it is not safe.
fn settle(mut fixes: Vec<Fix>) -> Vec<Fix> {
    if fixes.first().is_some_and(|f| f.applicability == Applicability::Safe) {
        fixes.truncate(1);
    }
    for f in fixes.iter_mut().skip(1) {
        f.applicability = Applicability::Suggested;
    }
    fixes
}

/// How many items a text seems to have.
fn items(src: &str) -> usize {
    ["fn", "type", "machine"].iter().map(|w| crate::repair::occurrences(src, w, 0).len()).sum()
}

struct Found {
    /// In source positions, with the fixes that were considered for it.
    diag: Diag,
    /// What has been done about it so far.
    done: Vec<Fix>,
    /// Diagnostics whose fixes cannot be told apart have the same group.
    group: usize,
}

struct Mender<'a> {
    patch: Patch<'a>,
    found: Vec<Found>,
    budget: usize,
}

/// Every error in `src`, which has at least one.
pub fn diagnose(src: &str) -> Vec<Diag> {
    let mut m = Mender { patch: Patch { src, edits: vec![] }, found: vec![], budget: BUDGET };
    if m.syntax() {
        m.choose();
        m.types();
    }
    m.report()
}

impl Mender<'_> {
    /// Can `n` bytes more be read?
    fn spend(&mut self, n: usize) -> bool {
        let ok = self.budget >= n;
        self.budget = self.budget.saturating_sub(n);
        ok
    }
    fn add(&mut self, mut diag: Diag) -> usize {
        diag.span = self.patch.span(diag.span).unwrap_or_default();
        diag.notes = diag.notes.into_iter().filter_map(|(m, s)| Some((m, self.patch.span(s)?))).collect();
        diag.fixes = diag.fixes.iter().filter_map(|f| self.patch.fix(f)).collect();
        self.found.push(Found { diag, done: vec![], group: self.found.len() });
        self.found.len() - 1
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.found[a].group, self.found[b].group);
        self.found.iter_mut().filter(|f| f.group == b).for_each(|f| f.group = a);
    }
    fn apply(&mut self, fix: &Fix, owner: usize) {
        let count = |m: &Self, o: usize| m.patch.edits.iter().filter(|e| e.1 == o).count();
        let before: Vec<usize> = (0..self.found.len()).map(|o| count(self, o)).collect();
        self.patch.apply(fix, owner);
        self.found[owner].done.push(fix.clone());
        // A fix that wrote over some of what another one did cannot be told apart from it any more.
        for (o, n) in before.into_iter().enumerate() {
            if o != owner && count(self, o) < n {
                self.join(owner, o);
            }
        }
    }

    /// Mends syntax errors until the text parses. False if it never does, or if that took throwing items away: then
    /// the checker would only complain about what is missing.
    fn syntax(&mut self) -> bool {
        // Was the last fix a shot in the dark? Then the next error is most likely its doing, not the author's.
        let (mut unsure, mut steps, mut whole) = (false, 0, true);
        loop {
            let cur = self.patch.text();
            let Some(mut stop) = first_error(&cur) else { return whole };
            let fixes = std::mem::take(&mut stop.diag.fixes);
            let only = fixes.len() == 1;
            // A safe fix has one reading, so any progress confirms it. A guess has to do better than that.
            let clears = |(g, f): &(usize, Fix)| *g >= CLEAR || *g > 0 && f.applicability == Applicability::Safe;
            let mut tried: Vec<(usize, Fix)> = vec![];
            for f in fixes {
                let enough = tried.iter().filter(|t| clears(t)).count();
                if enough < if f.blunt { 1 } else { MAX_FIXES } && !tried.iter().any(|(_, t)| t.edits == f.edits) && (only || self.spend(cur.len())) {
                    tried.push((if only { usize::MAX } else { gain(&cur, &stop, &f) }, f));
                }
            }
            let clear = tried.iter().any(clears);
            if clear {
                tried.retain(clears);
            } else {
                tried.sort_by_key(|(g, _)| std::cmp::Reverse(*g));
                tried.truncate(1);
            }
            let Some((gained, best)) = tried.first().cloned() else { return false };
            steps += 1;
            let stuck = gained == 0 || steps > MAX_ERRORS;
            let cascade = unsure || self.patch.span(stop.diag.span).is_none() || self.patch.fix(&best).is_none();
            let owner = if cascade && !self.found.is_empty() {
                self.found.len() - 1
            } else {
                stop.diag.fixes = settle(tried.into_iter().map(|(_, f)| f).collect());
                self.add(stop.diag)
            };
            if stuck {
                return false;
            }
            self.apply(&best, owner);
            whole &= !best.blunt || items(&cur) <= items(&self.patch.text());
            unsure = !clear;
        }
    }

    /// Now that the whole text parses, the checker can tell which of several fixes for a syntax error was the right one.
    fn choose(&mut self) {
        let mut fewest = errors(&self.patch.text());
        for i in 0..self.found.len() {
            for j in 1..self.found[i].diag.fixes.len() {
                let untouched = self.found[i].done.len() == 1 && !self.found.iter().enumerate().any(|(k, f)| k != i && f.group == self.found[i].group);
                if fewest == 0 || !untouched || !self.spend(self.patch.src.len()) {
                    continue;
                }
                let other = self.found[i].diag.fixes[j].clone();
                let mut edits: Vec<(Edit, usize)> = self.patch.edits.iter().filter(|(_, o)| *o != i).cloned().collect();
                if !other.edits.iter().all(|e| edits.iter().all(|(f, _)| independent(e, f))) {
                    continue;
                }
                edits.extend(other.edits.iter().map(|e| (e.clone(), i)));
                edits.sort_by_key(|(e, _)| (e.span.start, e.span.end));
                let n = errors(&Patch { src: self.patch.src, edits: edits.clone() }.text());
                if n < fewest {
                    fewest = n;
                    self.patch.edits = edits;
                    self.found[i].done = vec![other];
                    self.found[i].diag.fixes.swap(0, j);
                }
            }
        }
    }

    /// The alternatives that leave the fewest errors, in their own order.
    fn rank(&mut self, cur: &str, fixes: &[Fix]) -> Vec<Fix> {
        let mut tried: Vec<(usize, Fix)> = vec![];
        for f in fixes {
            if fixes.len() > 1 && !tried.iter().any(|(_, t)| t.edits == f.edits) && self.spend(cur.len()) {
                tried.push((errors(&splice(cur, &f.edits.iter().collect::<Vec<_>>())), f.clone()));
            }
        }
        let Some(fewest) = tried.iter().map(|(n, _)| *n).min() else { return settle(fixes.iter().take(MAX_FIXES).cloned().collect()) };
        settle(tried.into_iter().filter(|(n, _)| *n == fewest).map(|(_, f)| f).take(MAX_FIXES).collect())
    }

    /// Mends what the checker finds.
    fn types(&mut self) {
        let check_now = |m: &Self| {
            let text = m.patch.text();
            parse(&text).map(|items| check(&text, &items)).unwrap_or_default()
        };
        let mut now = check_now(self);
        let mut open: Vec<usize> = vec![];
        for d in &now {
            if self.patch.span(d.span).is_some() {
                open.push(self.add(d.clone()));
            }
        }
        let (mut last, mut cascade, mut given_up) = (None, 0, vec![]);
        while !now.is_empty() && self.spend(self.patch.src.len()) {
            let key = |m: &Self, d: &Diag| (d.code, m.patch.span(d.span));
            let known = |m: &Self, d: &Diag| open.iter().copied().find(|i| (m.found[*i].diag.code, Some(m.found[*i].diag.span)) == key(m, d));
            // An error that was not there before is the last fix's doing, and has to be dealt with as part of it.
            let news = now.iter().find(|d| known(self, d).is_none() && !given_up.contains(&key(self, d)));
            let (d, owner) = match news {
                Some(d) => (d.clone(), last.or_else(|| self.patch.owner(d.span.start))),
                None => match now.iter().find_map(|d| Some((d, known(self, d)?))) {
                    Some((d, i)) => (d.clone(), Some(i)),
                    None => break,
                },
            };
            let Some(owner) = owner else { break };
            cascade = if news.is_some() { cascade + 1 } else { 0 };
            if cascade > MAX_CASCADE {
                given_up.extend(now.iter().filter(|d| known(self, d).is_none()).map(|d| key(self, d)));
                cascade = 0;
                continue;
            }
            let cur = self.patch.text();
            let fixes = self.rank(&cur, &d.fixes);
            if news.is_none() {
                self.found[owner].diag.fixes = fixes.iter().filter_map(|f| self.patch.fix(f)).collect();
                open.retain(|i| *i != owner);
            }
            self.apply(&fixes[0], owner);
            last = Some(owner);
            now = check_now(self);
            // What went away along with this error had the same cause.
            let still: Vec<_> = now.iter().map(|d| key(self, d)).collect();
            let gone: Vec<usize> = open.iter().copied().filter(|i| !still.contains(&(self.found[*i].diag.code, Some(self.found[*i].diag.span)))).collect();
            for i in gone {
                self.join(owner, i);
                open.retain(|o| *o != i);
            }
        }
    }

    fn report(mut self) -> Vec<Diag> {
        // Two edits in one place have an order, which only a single fix can keep.
        for i in 1..self.patch.edits.len() {
            let ((a, x), (b, y)) = (self.patch.edits[i - 1].clone(), self.patch.edits[i].clone());
            if !independent(&a, &b) {
                self.join(x, y);
            }
        }
        let mut out = vec![];
        for (i, f) in self.found.iter().enumerate() {
            let mut d = f.diag.clone();
            let edits: Vec<Edit> = self.patch.edits.iter().filter(|(_, o)| self.found[*o].group == f.group).map(|(e, _)| e.clone()).collect();
            if !edits.is_empty() {
                // Its own fix first, then whatever else is in the group.
                let others = self.found.iter().enumerate().filter(|(j, g)| *j != i && g.group == f.group).map(|(_, g)| g);
                let mut titles: Vec<&str> = vec![];
                for fix in std::iter::once(f).chain(others).flat_map(|g| &g.done) {
                    if !titles.contains(&fix.title.as_str()) {
                        titles.push(&fix.title);
                    }
                }
                let safe = self.found.iter().filter(|g| g.group == f.group).all(|g| g.done.iter().all(|f| f.applicability == Applicability::Safe));
                let title = titles.join(", then ");
                let whole = if safe { Fix::safe(title, edits) } else { Fix::suggested(title, edits) };
                let mut fixes = vec![whole];
                // The part of it that is safe on its own is still worth having on its own.
                let keep = |f: &&Fix| f.edits != fixes[0].edits && (f.applicability == Applicability::Safe || f.edits != d.fixes[0].edits);
                let more: Vec<Fix> = d.fixes.iter().filter(keep).cloned().collect();
                fixes.extend(more);
                fixes.truncate(MAX_FIXES);
                d.fixes = fixes;
            }
            d.fixes.truncate(MAX_FIXES);
            out.push(d);
        }
        sort_diags(&mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Edits made one after another have to come to the same as all of them at once, or fixes would garble programs.
    #[test]
    fn a_patch_is_the_same_as_its_edits_in_turn() {
        let mut seed = 7u64;
        let mut below = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        for _ in 0..20_000 {
            let src = "abcdefghijkl";
            let (mut patch, mut text) = (Patch { src, edits: vec![] }, src.to_string());
            for step in 0..1 + below(7) {
                let start = below(text.len() + 1);
                let end = (start + below(4) * below(2)).min(text.len());
                let insert = &"XYZ"[..below(4)];
                if start == end && insert.is_empty() {
                    continue;
                }
                let e = Edit::replace(Span::new(start, end), insert);
                patch.edit(&e, step);
                text.replace_range(start..end, insert);
                assert_eq!(patch.text(), text, "after {:?}: {:?}", e, patch.edits);
                for (s, i) in patch.pieces() {
                    assert_eq!(text[s.start..s.end], patch.edits[i].0.insert, "{:?}", patch.edits);
                }
                assert!(patch.edits.windows(2).all(|w| w[0].0.span.end <= w[1].0.span.start), "{:?}", patch.edits);
            }
        }
    }
}
