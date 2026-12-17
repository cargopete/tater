mod core;
pub use self::core::*;
use serde::Serialize;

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

pub fn to_json(d: &Diag, file: &str, lm: &LineMap) -> JDiag {
    JDiag {
        code: d.code,
        severity: "error",
        slug: d.slug(),
        message: d.message.clone(),
        file: file.to_string(),
        span: lm.jspan(d.span),
        notes: d.notes.iter().map(|(m, s)| JNote { message: m.clone(), span: lm.jspan(*s) }).collect(),
        fixes: d
            .fixes
            .iter()
            .map(|f| JFix { title: f.title.clone(), applicability: f.applicability.as_str(), edits: f.edits.iter().map(|e| lm.jedit(e)).collect() })
            .collect(),
        explain: format!("tato explain {}", d.code),
    }
}

/// NDJSON: one diagnostic per line, then a summary line.
pub fn render_json(diags: &[Diag], file: &str, src: &str) -> String {
    let lm = LineMap::new(src);
    let mut out = String::new();
    for d in diags {
        out.push_str(&serde_json::to_string(&to_json(d, file, &lm)).unwrap());
        out.push('\n');
    }
    out.push_str(&format!("{{\"summary\":{{\"errors\":{},\"warnings\":0,\"ok\":{}}}}}\n", diags.len(), diags.is_empty()));
    out
}
