//! Documentation for every declaration; tato currently has no private visibility.
use crate::ast::Item;
use serde::Serialize;

#[derive(Serialize)]
pub struct Entry {
    pub name: String,
    pub kind: &'static str,
    pub signature: String,
    pub effects: Vec<String>,
    pub requires: Vec<String>,
    pub ensures: Vec<String>,
    pub doc: String,
    pub examples: Vec<String>,
}

pub fn entries(src: &str, items: &[Item]) -> Vec<Entry> {
    items
        .iter()
        .filter_map(|item| {
            let (name, kind, docs) = match item {
                Item::Fn(f) => (&f.name, if f.tool { "tool" } else { "fn" }, &f.doc),
                Item::Type(t) => (&t.name, "type", &t.doc),
                Item::Machine(m) => (&m.name, "machine", &m.doc),
                Item::Rule(r) => (&r.name, "rule", &r.doc),
                Item::Test(_) => return None,
            };
            let mut bare = item.clone();
            match &mut bare {
                Item::Fn(f) => f.doc.clear(),
                Item::Type(t) => t.doc.clear(),
                Item::Machine(m) => m.doc.clear(),
                Item::Rule(r) => r.doc.clear(),
                Item::Test(_) => unreachable!(),
            }
            let mut entry = Entry {
                name: name.clone(),
                kind,
                signature: crate::view::render(src, &[bare], false).trim().into(),
                effects: vec![],
                requires: vec![],
                ensures: vec![],
                doc: docs.join("\n"),
                examples: vec![],
            };
            if let Item::Fn(f) = item {
                entry.effects = f.declared_effects();
                entry.requires = f.requires.iter().map(|e| src[e.span.start..e.span.end].into()).collect();
                entry.ensures = f.ensures.iter().map(|e| src[e.span.start..e.span.end].into()).collect();
            }
            let mut example = None;
            for line in docs {
                if line.trim() == "```tato" && example.is_none() {
                    example = Some(String::new());
                } else if line.trim() == "```" {
                    if let Some(code) = example.take() {
                        entry.examples.push(code);
                    }
                } else if let Some(code) = &mut example {
                    code.push_str(line);
                    code.push('\n');
                }
            }
            if let Some(code) = example {
                entry.examples.push(code);
            }
            Some(entry)
        })
        .collect()
}

pub fn markdown(entries: &[Entry]) -> String {
    entries.iter().map(|e| format!("## {}\n\n```tato\n{}\n```\n\n{}\n\n", e.name, e.signature, e.doc)).collect()
}

pub fn html(entries: &[Entry]) -> String {
    let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let body: String = entries
        .iter()
        .map(|e| format!("<section><h2>{}</h2><pre>{}</pre><pre>{}</pre></section>\n", escape(&e.name), escape(&e.signature), escape(&e.doc)))
        .collect();
    format!("<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>tato documentation</title><body>{body}</body></html>\n")
}

pub fn run_examples(src: &str, items: &[Item]) -> Vec<crate::TestOutcome> {
    let mut out = vec![];
    for entry in entries(src, items) {
        for (index, code) in entry.examples.iter().enumerate() {
            let name = format!("doc {} {}", entry.name, index + 1);
            let combined = format!("{src}\ntest {name:?} {{\n{code}\n}}\n");
            let (parsed, diags) = crate::check_source(&combined);
            let result = if let Some(d) = diags.first() {
                Err(d.clone())
            } else {
                let parsed = parsed.unwrap();
                let Item::Test(test) = parsed.last().unwrap() else { unreachable!() };
                crate::interp::Interp::new(&combined, &parsed).run_test(test)
            };
            // Report at the original declaration, rather than a synthetic source offset.
            let result = result.map_err(|mut d| {
                d.span = crate::diag::Span::at(0);
                d
            });
            out.push(crate::TestOutcome { name, result });
        }
    }
    out
}
