pub fn overlaps(a: Span, b: Span) -> bool {
    a.start < b.end && b.start < a.end
}

pub fn merge_spans(spans: Vec<Span>) -> Vec<Span> {
    let mut out: Vec<Span> = vec![];
    for span in spans {
        match out.last_mut() {
            Some(last) if span.start <= last.end => last.end = last.end.max(span.end),
            _ => out.push(span),
        }
    }
    out
}

pub fn covered(spans: Vec<Span>) -> i64 {
    merge_spans(spans).iter().map(|span| span.end - span.start).sum()
}
