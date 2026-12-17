//! Diagnostics: spans, fixes, JSON (NDJSON) and human rendering.

use crate::explain;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Span {
        Span { start, end }
    }
    pub fn at(pos: usize) -> Span {
        Span { start: pos, end: pos }
    }
    pub fn to(self, other: Span) -> Span {
        Span { start: self.start.min(other.start), end: self.end.max(other.end) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applicability {
    Safe,
    Suggested,
}

impl Applicability {
    pub fn as_str(self) -> &'static str {
        match self {
            Applicability::Safe => "safe",
            Applicability::Suggested => "suggested",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub span: Span,
    pub insert: String,
}

impl Edit {
    pub fn insert(at: usize, text: impl Into<String>) -> Edit {
        Edit { span: Span::at(at), insert: text.into() }
    }
    pub fn replace(span: Span, text: impl Into<String>) -> Edit {
        Edit { span, insert: text.into() }
    }
    pub fn delete(span: Span) -> Edit {
        Edit { span, insert: String::new() }
    }
}

/// Edits that belong together: apply all of them or none.
#[derive(Clone, Debug, PartialEq)]
pub struct Fix {
    pub title: String,
    pub applicability: Applicability,
    pub edits: Vec<Edit>,
    /// Throws something away just to get past the error, so it is only offered when nothing else works.
    pub blunt: bool,
}

impl Fix {
    /// For a fix that has only one sensible reading.
    pub fn safe(title: impl Into<String>, edits: Vec<Edit>) -> Fix {
        Fix { title: title.into(), applicability: Applicability::Safe, edits: without_overlaps(edits), blunt: false }
    }
    /// For a best guess, or a hole (`todo()`) that someone has to fill.
    pub fn suggested(title: impl Into<String>, edits: Vec<Edit>) -> Fix {
        Fix { applicability: Applicability::Suggested, ..Fix::safe(title, edits) }
    }
    pub fn blunt(title: impl Into<String>, edits: Vec<Edit>) -> Fix {
        Fix { blunt: true, ..Fix::suggested(title, edits) }
    }
}

/// Deletions side by side can both claim the blank between them, and what is deleted needs no other change.
fn without_overlaps(mut edits: Vec<Edit>) -> Vec<Edit> {
    let mut order: Vec<usize> = (0..edits.len()).collect();
    order.sort_by_key(|i| (edits[*i].span.start, std::cmp::Reverse(edits[*i].span.end)));
    let (mut keep, mut cut): (Vec<bool>, Option<usize>) = (vec![true; edits.len()], None);
    for i in order {
        let e = edits[i].clone();
        match cut.map(|c| (c, edits[c].span)) {
            Some((c, s)) if e.span.start < s.end && e.span != Span::at(s.start) && (e.insert.is_empty() || e.span.end <= s.end) => {
                edits[c].span = s.to(e.span);
                keep[i] = false;
            }
            _ if e.insert.is_empty() => cut = Some(i),
            _ => {}
        }
    }
    let mut keep = keep.into_iter();
    edits.retain(|_| keep.next().unwrap());
    edits
}

#[derive(Clone, Debug)]
pub struct Diag {
    pub code: &'static str,
    pub message: String,
    pub span: Span,
    pub notes: Vec<(String, Span)>,
    pub fixes: Vec<Fix>,
}

impl Diag {
    /// A runtime failure. The compiler's own errors go through `error`, which asks for a fix.
    pub fn new(code: &'static str, span: Span, message: impl Into<String>) -> Diag {
        Diag { code, message: message.into(), span, notes: vec![], fixes: vec![] }
    }
    /// A compile error, with its fixes best first.
    pub fn error(code: &'static str, span: Span, message: impl Into<String>, fixes: Vec<Fix>) -> Diag {
        debug_assert!(!fixes.is_empty(), "{} has no fix", code);
        Diag { code, message: message.into(), span, notes: vec![], fixes }
    }
    pub fn note(mut self, message: impl Into<String>, span: Span) -> Diag {
        self.notes.push((message.into(), span));
        self
    }
    pub fn fix(mut self, fix: Fix) -> Diag {
        self.fixes.push(fix);
        self
    }
    pub fn slug(&self) -> &'static str {
        explain::slug(self.code)
    }
}

/// Deterministic order: by start byte, then end byte, then code, then message.
pub fn sort_diags(diags: &mut Vec<Diag>) {
    diags.sort_by(|a, b| (a.span.start, a.span.end, a.code, &a.message).cmp(&(b.span.start, b.span.end, b.code, &b.message)));
    diags.dedup_by(|a, b| a.code == b.code && a.span == b.span && a.message == b.message);
}

/// Maps byte offsets to 1-based line/col.
pub struct LineMap {
    starts: Vec<usize>,
    src: String,
}

impl LineMap {
    pub fn new(src: &str) -> LineMap {
        let mut starts = vec![0];
        for (i, c) in src.char_indices() {
            if c == '\n' {
                starts.push(i + 1);
            }
        }
        LineMap { starts, src: src.to_string() }
    }
    pub fn line_col(&self, byte: usize) -> (usize, usize) {
        let byte = byte.min(self.src.len());
        let line = match self.starts.binary_search(&byte) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let col = self.src[self.starts[line]..byte].chars().count() + 1;
        (line + 1, col)
    }
    pub fn line_text(&self, line: usize) -> &str {
        let start = self.starts[line - 1];
        let end = self.starts.get(line).map(|e| e - 1).unwrap_or(self.src.len());
        self.src[start..end.max(start)].trim_end_matches('\r')
    }
}

#[derive(Serialize)]
pub struct JPos {
    pub line: usize,
    pub col: usize,
    pub byte: usize,
}

#[derive(Serialize)]
pub struct JSpan {
    pub start: JPos,
    pub end: JPos,
}

#[derive(Serialize)]
pub struct JNote {
    pub message: String,
    /// Only for a note in another file than the diagnostic's own, such as the laws file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub span: JSpan,
}

#[derive(Serialize)]
pub struct JEdit {
    pub span: JSpan,
    /// What stands at `span` now, for readers that cannot count bytes and writers that want to be sure of the place.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub delete: String,
    pub insert: String,
}

#[derive(Serialize)]
pub struct JFix {
    pub title: String,
    pub applicability: &'static str,
    pub edits: Vec<JEdit>,
}

#[derive(Serialize)]
pub struct JDiag {
    pub code: &'static str,
    pub severity: &'static str,
    pub slug: &'static str,
    pub message: String,
    pub file: String,
    pub span: JSpan,
    pub notes: Vec<JNote>,
    pub fixes: Vec<JFix>,
    pub explain: String,
}

impl LineMap {
    pub fn jspan(&self, s: Span) -> JSpan {
        let (l1, c1) = self.line_col(s.start);
        let (l2, c2) = self.line_col(s.end);
        JSpan { start: JPos { line: l1, col: c1, byte: s.start }, end: JPos { line: l2, col: c2, byte: s.end } }
    }
    pub fn jedit(&self, e: &Edit) -> JEdit {
        JEdit { span: self.jspan(e.span), delete: self.src[e.span.start..e.span.end].to_string(), insert: e.insert.clone() }
    }
}

/// Where the text of a diagnostic comes from: the program, and with `--laws` the laws file that follows it in
/// the same string, starting at byte `base`.
pub struct Layout<'a> {
    pub file: &'a str,
    pub src: &'a str,
    pub laws: Option<(&'a str, usize)>,
}

impl<'a> Layout<'a> {
    pub fn one(file: &'a str, src: &'a str) -> Layout<'a> {
        Layout { file, src, laws: None }
    }
    /// The file that byte `at` is in, its text, and where that text starts in the whole string.
    fn part(&self, at: usize) -> (&'a str, &'a str, usize) {
        match self.laws {
            Some((name, base)) if at >= base => (name, &self.src[base..], base),
            Some((_, base)) => (self.file, &self.src[..base - 1], 0),
            None => (self.file, self.src, 0),
        }
    }
    fn locate(&self, s: Span) -> (&'a str, LineMap, Span) {
        let (file, text, base) = self.part(s.start);
        (file, LineMap::new(text), Span::new(s.start - base, s.end.saturating_sub(base).max(s.start - base)))
    }
}

pub fn to_json_in(d: &Diag, lay: &Layout, lm: &LineMap) -> JDiag {
    let (file, own, span) = lay.locate(d.span);
    // The caller's map is for the program, which is where fixes edit; a diagnostic in the laws file needs that file's own.
    let prog = lm;
    let lm = if file == lay.file { lm } else { &own };
    JDiag {
        code: d.code,
        severity: "error",
        slug: d.slug(),
        message: d.message.clone(),
        file: file.to_string(),
        span: lm.jspan(span),
        notes: d
            .notes
            .iter()
            .map(|(m, s)| {
                let (nf, nlm, ns) = lay.locate(*s);
                JNote { message: m.clone(), file: (nf != file).then(|| nf.to_string()), span: nlm.jspan(ns) }
            })
            .collect(),
        fixes: d
            .fixes
            .iter()
            .map(|f| JFix { title: f.title.clone(), applicability: f.applicability.as_str(), edits: f.edits.iter().map(|e| prog.jedit(e)).collect() })
            .collect(),
        explain: format!("tato explain {}", d.code),
    }
}

/// NDJSON: one diagnostic per line, then a summary line.
pub fn render_json(diags: &[Diag], file: &str, src: &str) -> String {
    render_json_in(diags, &Layout::one(file, src))
}

pub fn render_json_in(diags: &[Diag], lay: &Layout) -> String {
    let lm = LineMap::new(lay.part(0).1);
    let mut out = String::new();
    for d in diags {
        out.push_str(&serde_json::to_string(&to_json_in(d, lay, &lm)).unwrap());
        out.push('\n');
    }
    out.push_str(&format!("{{\"summary\":{{\"errors\":{},\"warnings\":0,\"ok\":{}}}}}\n", diags.len(), diags.is_empty()));
    out
}

pub fn render_human(d: &Diag, file: &str, src: &str) -> String {
    render_human_in(d, &Layout::one(file, src))
}

pub fn render_human_in(d: &Diag, lay: &Layout) -> String {
    let (file, lm, span) = lay.locate(d.span);
    let (line, col) = lm.line_col(span.start);
    let (eline, ecol) = lm.line_col(span.end);
    let mut out = format!("error[{}] {}: {}\n  --> {}:{}:{}\n", d.code, d.slug(), d.message, file, line, col);
    let text = lm.line_text(line);
    let gutter = format!("{}", line);
    let pad = " ".repeat(gutter.len());
    let width = if eline == line { ecol.saturating_sub(col).max(1) } else { text.chars().count().saturating_sub(col - 1).max(1) };
    out.push_str(&format!("{} |\n{} | {}\n{} | {}{}\n", pad, gutter, text, pad, " ".repeat(col - 1), "^".repeat(width)));
    for (m, s) in &d.notes {
        let (nf, nlm, ns) = lay.locate(*s);
        let (l, c) = nlm.line_col(ns.start);
        out.push_str(&format!("{} = note: {} ({}:{}:{})\n", pad, m, nf, l, c));
    }
    for f in &d.fixes {
        out.push_str(&format!("{} = fix ({}): {}\n", pad, f.applicability.as_str(), f.title));
    }
    out.push_str(&format!("{} = see: tato explain {}\n", pad, d.code));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fix_never_gets_in_its_own_way() {
        let (cut, put) = (|a, b| Edit::delete(Span::new(a, b)), |a, b| Edit::replace(Span::new(a, b), "x"));
        let edits = |v| Fix::safe("", v).edits;
        assert_eq!(edits(vec![cut(8, 12), cut(2, 9)]), [cut(2, 12)]);
        assert_eq!(edits(vec![cut(2, 9), put(4, 5), put(2, 3), put(12, 13)]), [cut(2, 9), put(12, 13)]);
        // At the edges of what is deleted there is nothing to settle.
        let apart = vec![put(9, 9), cut(2, 9), put(2, 2), cut(9, 11)];
        assert_eq!(edits(apart.clone()), apart);
    }
}
