//! What to report when something is wrong: every error, each with fixes that have been tried.
//!
//! Errors are mended one at a time in a copy: apply the best fix for the first error, look again, go on. So the parser
//! needs no recovery of its own, as it only ever has to find the first error. A fix is tried before it is offered. And
//! the fixes fit together: making the first one of every diagnostic, all at once, gives the mended copy.

use crate::check::check_counted;
use crate::diag::{sort_diags, Applicability, Diag, Edit, Fix, Span};
use crate::fix::{independent, splice};
use crate::lexer::lex;
use crate::parser::{parse, parse_tokens};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Beyond this many syntax errors the file is not a tato program.
const MAX_ERRORS: usize = 100;
/// A fix that gets the parser this many words further has probably understood the error (as in yacc).
const CLEAR: usize = 3;
/// How many times fixing one error may uncover another before that line of repair is given up.
const MAX_CASCADE: usize = 8;
/// How many bytes to read again while trying fixes, which takes about 0.2 s. After that the rest are offered untried.
const BUDGET: usize = 8_000_000;
const MAX_FIXES: usize = 3;
const HOPELESS: usize = 1000;

/// The source with fixes applied, able to say where in the source a piece of itself came from.
struct Patch<'a> {
    src: &'a str,
    /// Sorted and disjoint, in source positions, each with the diagnostic it belongs to.
    edits: Vec<(Edit, usize)>,
    /// Where the text of each edit lies in `text()`.
    places: Vec<Span>,
}

impl<'a> Patch<'a> {
    fn new(src: &'a str, edits: Vec<(Edit, usize)>) -> Patch<'a> {
        let mut p = Patch { src, edits, places: vec![] };
        p.place();
        p
    }
    fn place(&mut self) {
        let mut shift = 0isize;
        let place = |(e, _): &(Edit, usize)| {
            let start = (e.span.start as isize + shift) as usize;
            shift += e.insert.len() as isize - (e.span.end - e.span.start) as isize;
            Span::new(start, start + e.insert.len())
        };
        self.places = self.edits.iter().map(place).collect();
    }
    fn text(&self) -> String {
        splice(self.src, &self.edits.iter().map(|e| &e.0).collect::<Vec<_>>())
    }
    /// The source position of `at`, or the edit that wrote the text around it. At the seam of a deletion, `after`
    /// says which side is meant.
    fn origin(&self, at: usize, after: bool) -> Result<usize, usize> {
        let before = self.places.partition_point(|s| s.start < at || after && s.start == at && s.end == at);
        let Some(last) = before.checked_sub(1) else { return Ok(at) };
        if at < self.places[last].end {
            return Err(last);
        }
        Ok(at - self.places[last].end + self.edits[last].0.span.end)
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
        let before = self.places.partition_point(|s| s.start <= at);
        Some(self.edits.get(before.saturating_sub(1))?.1)
    }
    /// Makes an edit given in positions of `text()`.
    fn edit(&mut self, e: &Edit, owner: usize) {
        let touches = |s: &Span| s.start < e.span.end && e.span.start < s.end || s.start < e.span.start && e.span.end < s.end;
        let touched = self.places.iter().position(touches).zip(self.places.iter().rposition(touches));
        let new = match touched {
            Some((i, j)) => {
                let (a, b, first, last) = (self.places[i], self.places[j], self.edits[i].clone(), self.edits[j].clone());
                let (head, start) = match e.span.start > a.start {
                    true => (&first.0.insert[..e.span.start - a.start], first.0.span.start),
                    false => ("", self.origin(e.span.start, true).unwrap_or(first.0.span.start)),
                };
                let (tail, end) = match e.span.end < b.end {
                    true => (&last.0.insert[last.0.insert.len() - (b.end - e.span.end)..], last.0.span.end),
                    false => ("", self.origin(e.span.end, false).unwrap_or(last.0.span.end)),
                };
                Edit::replace(Span::new(start, end), format!("{}{}{}", head, e.insert, tail))
            }
            None => {
                let point = e.span.start == e.span.end;
                // An insertion at the end of earlier inserted text goes after it.
                let start = self.origin(e.span.start, !point).unwrap();
                Edit::replace(Span::new(start, if point { start } else { self.origin(e.span.end, false).unwrap() }), e.insert.clone())
            }
        };
        let at = match touched {
            Some((i, j)) => {
                self.edits.drain(i..=j);
                i
            }
            // An insertion at the seam of a deletion goes in front of it, as `origin` has it.
            None => self.places.partition_point(|s| s.start < e.span.start || s.start == e.span.start && s.end == s.start && e.span.end > e.span.start),
        };
        self.edits.insert(at, (new, owner));
        self.place();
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

#[derive(Clone)]
struct Stop {
    /// The lexer stopped, so the parser has yet to look.
    lexical: bool,
    diag: Diag,
}

fn first_error(src: &str) -> Option<Stop> {
    let (lexical, mut diag) = match lex(src) {
        Err(diag) => (true, diag),
        Ok(toks) => (false, parse_tokens(src, toks).err()?),
    };
    diag.fixes.retain(workable);
    Some(Stop { lexical, diag })
}

/// A repair that gets in its own way is a mistake in the repair, but no reason for the compiler to fall over.
fn workable(fix: &Fix) -> bool {
    let mut spans: Vec<Span> = fix.edits.iter().map(|e| e.span).collect();
    spans.sort();
    let ok = spans.iter().all(|s| s.start <= s.end) && spans.windows(2).all(|w| w[0].end <= w[1].start);
    debug_assert!(ok, "edits overlap: {:?}", fix);
    ok
}

fn words(text: &str) -> usize {
    let (mut n, mut inside) = (0, false);
    for c in text.chars() {
        let word = c.is_alphanumeric() || c == '_';
        n += (!c.is_whitespace() && !(word && inside)) as usize;
        inside = word;
    }
    n
}

/// How many words `fix` takes away.
fn loss(src: &str, fix: &Fix) -> usize {
    fix.edits.iter().map(|e| words(&src[e.span.start..e.span.end])).sum()
}

/// How many words `fix` moves the first error on by.
fn gain(src: &str, stop: &Stop, fix: &Fix) -> usize {
    let mut patch = Patch::new(src, vec![]);
    patch.apply(fix, 0);
    let text = patch.text();
    let Some(next) = first_error(&text) else { return usize::MAX };
    if stop.lexical != next.lexical {
        return if stop.lexical { usize::MAX } else { 0 };
    }
    let (from, to) = (stop.diag.span.start, next.diag.span.start);
    if src[from..].trim().is_empty() && text[to..].trim().is_empty() {
        // At the end of the file there are no words to gain, but asking for something else is progress.
        return (stop.diag.message != next.diag.message) as usize;
    }
    let to = patch.origin(to, true).unwrap_or_else(|i| patch.edits[i].0.span.start);
    words(src.get(from..to).unwrap_or(""))
}

/// The part of a text around a syntax error, in positions of its own. Reading that is enough to see whether a fix works.
struct Window {
    at: usize,
    text: String,
    stop: Stop,
}

impl Window {
    /// The item with the error in it and the one after. An item that has only just begun is not where the trouble is.
    fn new(src: &str, stop: &Stop) -> Window {
        let at = stop.diag.span.start;
        let opens = |i: &usize| crate::repair::ITEMS.iter().any(|k| src[*i..].strip_prefix(k).is_some_and(|r| r.starts_with([' ', '\n', '\t'])));
        let lines = || std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).filter(opens);
        // Doc lines go with the item below them.
        let docs = |i: usize| {
            let mut top = i;
            while let Some(line) = src[..top].strip_suffix('\n').map(|s| s.rfind('\n').map_or(0, |i| i + 1)).filter(|l| src[*l..].starts_with("///")) {
                top = line;
            }
            top
        };
        let start = lines().take_while(|i| *i < at).last().map_or(0, docs);
        let end = lines().filter(|i| *i > at).nth(1).map_or(src.len(), docs);
        let here = Span::new(at - start, (stop.diag.span.end - start).min(end - start));
        let same = first_error(&src[start..end]).is_some_and(|s| s.diag.span.start == here.start && s.diag.message == stop.diag.message);
        let (start, end, span) = if same { (start, end, here) } else { (0, src.len(), stop.diag.span) };
        let diag = Diag { span, fixes: vec![], notes: vec![], ..stop.diag.clone() };
        Window { at: start, text: src[start..end].to_string(), stop: Stop { lexical: stop.lexical, diag } }
    }
    /// What `fix` does in here.
    fn fix(&self, fix: &Fix) -> Fix {
        let end = self.at + self.text.len();
        let inside = fix.edits.iter().filter(|e| self.at <= e.span.start && e.span.end <= end);
        let edits = inside.map(|e| Edit { span: Span::new(e.span.start - self.at, e.span.end - self.at), insert: e.insert.clone() }).collect();
        Fix { edits, ..fix.clone() }
    }
}

/// Did a fix get the parser clear of the error? A safe fix has one reading, so any progress confirms it. A guess has to
/// do better than that.
fn clears((gained, fix): &(usize, Fix)) -> bool {
    *gained >= CLEAR || *gained > 0 && fix.applicability == Applicability::Safe
}

/// How many errors there are, leaving out those that `tato fix` would deal with.
fn count_unsafe(diags: &[Diag]) -> usize {
    diags.iter().filter(|d| !d.fixes.iter().any(|f| f.applicability == Applicability::Safe)).count()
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

/// Every error in `src`, given what the checker says if it got that far.
pub fn diagnose(src: &str, checked: Option<Vec<Diag>>) -> Vec<Diag> {
    within(BUDGET, src, checked)
}

fn within(mut budget: usize, src: &str, checked: Option<Vec<Diag>>) -> Vec<Diag> {
    let mut out = run(src, checked, &mut budget);
    let before = tally(&out);
    let mut tried: Vec<(Vec<Edit>, Tally)> = vec![];
    for d in &mut out {
        for (i, f) in d.fixes.iter_mut().enumerate().filter(|(_, f)| f.applicability == Applicability::Safe) {
            // `safe` promises that the error goes away and that no other comes in its place.
            if budget > 0 && !tried.iter().any(|(e, _)| *e == f.edits) {
                let left = run(&splice(src, &f.edits.iter().collect::<Vec<_>>()), None, &mut budget);
                // A trial that was cut short has not seen every error.
                if budget > 0 {
                    tried.push((f.edits.clone(), tally(&left)));
                }
            }
            let Some((_, after)) = tried.iter().find(|(e, _)| *e == f.edits) else {
                // Out of time: a fix that is only part of a longer one is the kind that breaks the promise.
                if i > 0 {
                    f.applicability = Applicability::Suggested;
                }
                continue;
            };
            let of = |t: &Tally, k: &(&'static str, String)| t.get(k).copied().unwrap_or(0);
            let key = (d.code, d.message.clone());
            if of(after, &key) >= of(&before, &key) || after.iter().any(|(k, n)| *n > of(&before, k)) {
                f.applicability = Applicability::Suggested;
            }
        }
    }
    out
}

type Tally = BTreeMap<(&'static str, String), usize>;

fn tally(diags: &[Diag]) -> Tally {
    let mut t = Tally::new();
    diags.iter().for_each(|d| *t.entry((d.code, d.message.clone())).or_default() += 1);
    t
}

fn run(src: &str, checked: Option<Vec<Diag>>, budget: &mut usize) -> Vec<Diag> {
    let mut m = Mender { patch: Patch::new(src, vec![]), found: vec![], budget: *budget };
    if checked.is_some() || m.syntax() {
        let mut now = checked.or_else(|| m.choose()).unwrap_or_default();
        now.iter_mut().for_each(|d| d.fixes.retain(workable));
        m.types(now);
    }
    *budget = m.budget;
    m.report()
}

/// What tells one of the checker's diagnostics from another while the text around them changes.
type Key = (&'static str, Option<Span>);

impl Mender<'_> {
    /// Can `n` bytes more be read?
    fn spend(&mut self, n: usize) -> bool {
        let ok = self.budget >= n;
        self.budget = self.budget.saturating_sub(n);
        ok
    }
    /// What the checker says about `text`, if it parses. The reading is paid for, the thinking is charged here.
    fn check(&mut self, text: &str) -> Option<Vec<Diag>> {
        let (mut diags, work) = check_counted(text, &parse(text).ok()?);
        self.budget = self.budget.saturating_sub(work);
        diags.iter_mut().for_each(|d| d.fixes.retain(workable));
        Some(diags)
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
        let count = |m: &Self| {
            let mut n = vec![0; m.found.len()];
            m.patch.edits.iter().for_each(|e| n[e.1] += 1);
            n
        };
        let before = count(self);
        self.patch.apply(fix, owner);
        self.found[owner].done.push(fix.clone());
        // A fix that wrote over some of what another one did cannot be told apart from it any more.
        for (o, (n, m)) in before.into_iter().zip(count(self)).enumerate() {
            if o != owner && m < n {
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
            // With nothing left to read it with, the rest of a huge file has to wait for the next run.
            if !self.spend(cur.len()) && steps > 0 {
                return false;
            }
            let Some(mut stop) = first_error(&cur) else { return whole };
            let fixes = std::mem::take(&mut stop.diag.fixes);
            let only = fixes.len() == 1;
            let near = Window::new(&cur, &stop);
            let mut tried: Vec<(usize, Fix)> = vec![];
            for f in &fixes {
                let enough = tried.iter().filter(|t| clears(t)).count();
                if enough < if f.blunt { 1 } else { MAX_FIXES } && !tried.iter().any(|(_, t)| t.edits == f.edits) && (only || self.spend(near.text.len())) {
                    tried.push((if only { usize::MAX } else { gain(&near.text, &near.stop, &near.fix(f)) }, f.clone()));
                }
            }
            let clear = tried.iter().any(clears);
            if clear {
                tried.retain(clears);
                let (_, f) = &tried[0];
                if f.blunt && loss(&cur, f) > 1 {
                    if let Some(f) = self.small_steps(&near, &fixes, loss(&cur, f)) {
                        tried = vec![(usize::MAX, f)];
                    }
                }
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

    /// A fix made of steps that each lose a word at most, and all together fewer than `limit`.
    fn small_steps(&mut self, near: &Window, fixes: &[Fix], limit: usize) -> Option<Fix> {
        let mut patch = Patch::new(&near.text, vec![]);
        let (mut titles, mut lost): (Vec<String>, usize) = (vec![], 0);
        let (mut text, mut stop) = (near.text.clone(), near.stop.clone());
        let mut fixes: Vec<Fix> = fixes.iter().map(|f| near.fix(f)).collect();
        for _ in 0..MAX_CASCADE {
            let mut best: Option<(usize, Fix)> = None;
            for f in fixes.into_iter().filter(|f| loss(&text, f) <= 1) {
                if best.as_ref().is_none_or(|(g, _)| *g < CLEAR) && self.spend(text.len()) {
                    let g = gain(&text, &stop, &f);
                    if g > best.as_ref().map_or(0, |b| b.0) {
                        best = Some((g, f));
                    }
                }
            }
            let (gained, f) = best?;
            lost += loss(&text, &f);
            if lost >= limit {
                return None;
            }
            patch.apply(&f, 0);
            titles.push(f.title);
            text = patch.text();
            let next = first_error(&text);
            if gained >= CLEAR || next.is_none() {
                let edits = patch.edits.into_iter().map(|(e, _)| Edit { span: Span::new(e.span.start + near.at, e.span.end + near.at), ..e });
                return Some(Fix::blunt(titles.join(", then "), edits.collect()));
            }
            stop = next?;
            fixes = std::mem::take(&mut stop.diag.fixes);
        }
        None
    }

    /// Now that the whole text parses, the checker can tell which of several fixes for a syntax error was the right one.
    /// Returns what it says in the end.
    fn choose(&mut self) -> Option<Vec<Diag>> {
        let mut now = self.check(&self.patch.text())?;
        for i in 0..self.found.len() {
            for j in 1..self.found[i].diag.fixes.len() {
                let untouched = self.found[i].done.len() == 1 && !self.found.iter().enumerate().any(|(k, f)| k != i && f.group == self.found[i].group);
                if count_unsafe(&now) == 0 || !untouched || !self.spend(self.patch.src.len()) {
                    continue;
                }
                let other = self.found[i].diag.fixes[j].clone();
                let mut edits: Vec<(Edit, usize)> = self.patch.edits.iter().filter(|(_, o)| *o != i).cloned().collect();
                if !other.edits.iter().all(|e| edits.iter().all(|(f, _)| independent(e, f))) {
                    continue;
                }
                edits.extend(other.edits.iter().map(|e| (e.clone(), i)));
                edits.sort_by_key(|(e, _)| (e.span.start, e.span.end));
                let patch = Patch::new(self.patch.src, edits);
                if let Some(then) = self.check(&patch.text()).filter(|d| count_unsafe(d) < count_unsafe(&now)) {
                    (now, self.patch) = (then, patch);
                    self.found[i].done = vec![other];
                    self.found[i].diag.fixes.swap(0, j);
                }
            }
        }
        Some(now)
    }

    /// The fixes for `d` that leave the fewest errors, in their own order.
    fn rank(&mut self, cur: &str, d: &Diag, now: &[Diag]) -> Vec<Fix> {
        let same = |ds: &[Diag]| ds.iter().filter(|x| x.code == d.code && x.message == d.message).count();
        let mut tried: Vec<(usize, Fix)> = vec![];
        for f in &d.fixes {
            if d.fixes.len() > 1 && !tried.iter().any(|(_, t)| t.edits == f.edits) && self.spend(cur.len()) {
                let left = self.check(&splice(cur, &f.edits.iter().collect::<Vec<_>>()));
                // One that does not even deal with its own error comes last.
                let n = left.map_or(usize::MAX, |left| count_unsafe(&left) + if same(&left) < same(now) { 0 } else { HOPELESS });
                tried.push((n, f.clone()));
            }
        }
        let Some(fewest) = tried.iter().map(|(n, _)| *n).min() else { return settle(d.fixes.iter().take(MAX_FIXES).cloned().collect()) };
        settle(tried.into_iter().filter(|(n, _)| *n == fewest).map(|(_, f)| f).take(MAX_FIXES).collect())
    }

    /// Mends what the checker finds, which is `now` to begin with.
    fn types(&mut self, mut now: Vec<Diag>) {
        let keys = |m: &Self, ds: &[Diag]| -> Vec<Key> { ds.iter().map(|d| (d.code, m.patch.span(d.span))).collect() };
        let mut is = keys(self, &now);
        let mut open: Vec<usize> = vec![];
        for (d, (_, at)) in now.iter().zip(&is) {
            if at.is_some() {
                open.push(self.add(d.clone()));
            }
        }
        let (mut last, mut cascade, mut given_up) = (None, 0, HashSet::new());
        while !now.is_empty() && self.spend(self.patch.src.len()) {
            let mut known: HashMap<Key, usize> = HashMap::new();
            for i in &open {
                known.entry((self.found[*i].diag.code, Some(self.found[*i].diag.span))).or_insert(*i);
            }
            // An error that was not there before is the last fix's doing, and has to be dealt with as part of it.
            let news = (0..now.len()).find(|n| !known.contains_key(&is[*n]) && !given_up.contains(&is[*n]));
            let next = news.or_else(|| (0..now.len()).find(|n| known.contains_key(&is[*n])));
            let Some(d) = next.map(|n| now[n].clone()) else { break };
            let owner = if news.is_some() { last.or_else(|| self.patch.owner(d.span.start)) } else { next.map(|n| known[&is[n]]) };
            let Some(owner) = owner else { break };
            cascade = if news.is_some() { cascade + 1 } else { 0 };
            if cascade > MAX_CASCADE {
                given_up.extend(is.iter().filter(|k| !known.contains_key(*k)).copied());
                cascade = 0;
                continue;
            }
            let cur = self.patch.text();
            let fixes = self.rank(&cur, &d, &now);
            if news.is_none() {
                self.found[owner].diag.fixes = fixes.iter().filter_map(|f| self.patch.fix(f)).collect();
                open.retain(|i| *i != owner);
            }
            let Some(best) = fixes.first() else {
                given_up.insert((d.code, self.patch.span(d.span)));
                continue;
            };
            self.apply(best, owner);
            last = Some(owner);
            now = self.check(&self.patch.text()).unwrap_or_default();
            is = keys(self, &now);
            // What went away along with this error had the same cause.
            let still: HashSet<&Key> = is.iter().collect();
            let gone = |i: &usize| !still.contains(&(self.found[*i].diag.code, Some(self.found[*i].diag.span)));
            let (went, stayed): (Vec<usize>, Vec<usize>) = open.iter().partition(|i| gone(i));
            went.into_iter().for_each(|i| self.join(owner, i));
            open = stayed;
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
            let mut edits: Vec<Edit> = vec![];
            for (e, _) in self.patch.edits.iter().filter(|(_, o)| self.found[*o].group == f.group) {
                match edits.last_mut() {
                    // Insertions in one place are one insertion.
                    Some(l) if l.span == e.span && e.span.start == e.span.end => l.insert += &e.insert,
                    _ => edits.push(e.clone()),
                }
            }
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

    /// Whenever the time runs out, no second fix may look safer than it does with all the time in the world.
    #[test]
    fn a_trial_that_was_cut_short_is_no_proof() {
        let states = "  states Queued, Running, Done\n";
        let src = format!("machine Job {{\n{}{}  initial Queued\n  final Done\n  on start: Queued -> Running\n  on abort: _ -> Done\n}}\n", states, states);
        let safe = |budget: usize| {
            let others = within(budget, &src, None).into_iter().flat_map(|d| d.fixes.into_iter().skip(1));
            others.filter(|f| f.applicability == Applicability::Safe).map(|f| f.edits).collect::<Vec<_>>()
        };
        let all = safe(usize::MAX);
        for budget in (0..50_000).step_by(100) {
            assert!(safe(budget).iter().all(|f| all.contains(f)), "{} is too little to tell", budget);
        }
    }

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
            let (mut patch, mut text) = (Patch::new(src, vec![]), src.to_string());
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
                for (s, (e, _)) in patch.places.iter().zip(&patch.edits) {
                    assert_eq!(text[s.start..s.end], e.insert, "{:?}", patch.edits);
                }
                assert!(patch.edits.windows(2).all(|w| w[0].0.span.end <= w[1].0.span.start), "{:?}", patch.edits);
            }
        }
    }
}
