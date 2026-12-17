//! One-shot queries over checker results. Positions are one-based byte columns.
use crate::{ast::Item, diag::LineMap};
use std::collections::BTreeSet;

pub fn run(src: &str, operation: &str, argument: Option<&str>, all: bool, json: bool, max_lines: usize) -> Result<String, String> {
    if max_lines == 0 {
        return Err("--max-lines must be positive".into());
    }
    let items = crate::parser::parse(src).map_err(|_| "cannot query a file with syntax errors".to_string())?;
    let checked = crate::check::indexed(src, &items);
    let lm = LineMap::new(src);
    let mut rows = vec![];
    let mut add = |span: crate::diag::Span, text: String, test: bool| {
        let (line, col) = lm.line_col(span.start);
        rows.push(serde_json::json!({"line":line,"col":col,"text":text,"test":test}));
    };
    let arg = argument.unwrap_or("");
    if operation != "outline" && arg.is_empty() {
        return Err(format!("{} requires an argument", operation));
    }
    let signature = |f: &crate::ast::FnDecl| format!("({}) -> {}", f.params.iter().map(|p| p.ty.to_string()).collect::<Vec<_>>().join(", "), f.ret);
    let normal = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    match operation {
        "outline" | "def" | "find" => {
            for item in &items {
                let (name, span, text, test) = match item {
                    Item::Fn(f) => (&f.name, f.name_span, format!("fn {}{}", f.name, signature(f)), false),
                    Item::Type(t) => (&t.name, t.name_span, crate::view::render(src, std::slice::from_ref(item), false).trim().to_string(), false),
                    Item::Machine(m) => (&m.name, m.name_span, format!("machine {}", m.name), false),
                    Item::Rule(r) => (&r.name, r.span, format!("rule {:?}", r.name), false),
                    Item::Test(t) => (&t.name, t.span, format!("test {:?}", t.name), true),
                };
                let matches = match operation {
                    "outline" => true,
                    "def" => name == arg,
                    _ => matches!(item, Item::Fn(f) if normal(&signature(f)) == normal(arg)),
                };
                if matches {
                    add(span, text, test);
                }
            }
        }
        "refs" | "callers" => {
            let mut targets = BTreeSet::from([arg.to_string()]);
            let mut seen = BTreeSet::new();
            loop {
                let before = targets.len();
                for (callee, span) in &checked.query_calls {
                    if !targets.contains(callee) {
                        continue;
                    }
                    let owner = items.iter().find_map(|it| match it {
                        Item::Fn(f)
                            if f.body.span.start <= span.start && span.end <= f.body.span.end
                                || f.requires.iter().chain(&f.ensures).any(|e| e.span.start <= span.start && span.end <= e.span.end) =>
                        {
                            Some((f.name.clone(), f.name_span, false))
                        }
                        Item::Test(t) if t.body.span.start <= span.start && span.end <= t.body.span.end => Some((t.name.clone(), t.span, true)),
                        _ => None,
                    });
                    if let Some((name, owner_span, test)) = owner {
                        let at = if operation == "refs" { *span } else { owner_span };
                        if seen.insert(at.start) {
                            add(at, name.clone(), test);
                        }
                        if all && operation == "callers" && !test {
                            targets.insert(name);
                        }
                    }
                }
                if !all || operation == "refs" || targets.len() == before {
                    break;
                }
            }
        }
        "type-at" => {
            let (line, col) = arg.split_once(':').ok_or("expected line:col")?;
            let line: usize = line.parse().map_err(|_| "invalid line")?;
            let col: usize = col.parse().map_err(|_| "invalid column")?;
            let source_line = src.split_inclusive('\n').nth(line.saturating_sub(1)).ok_or("position outside source")?;
            if line == 0 || col == 0 || col > source_line.trim_end_matches('\n').len() {
                return Err("position outside source".into());
            }
            let offset = src.split_inclusive('\n').take(line - 1).map(str::len).sum::<usize>() + col - 1;
            if let Some((span, ty)) = checked.query_types.iter().filter(|(s, _)| s.start <= offset && offset < s.end).min_by_key(|(s, _)| s.end - s.start) {
                add(*span, ty.to_string(), false);
            }
        }
        _ => return Err(format!("unknown query `{}`", operation)),
    }
    rows.sort_by_key(|r| (r["line"].as_u64(), r["col"].as_u64()));
    let total = rows.len();
    let mut used = 0;
    let mut count = 0;
    for row in &rows {
        let lines = if json { 1 } else { row["text"].as_str().unwrap().lines().count() };
        let reserve = usize::from(count + 1 < total);
        if used + lines + reserve > max_lines {
            break;
        }
        used += lines;
        count += 1;
    }
    rows.truncate(count);
    let omitted = total - count;
    if json {
        return Ok(format!("{}\n", serde_json::json!({"items": rows, "omitted": omitted})));
    }
    let mut out = String::new();
    for row in rows {
        out.push_str(&format!("{}:{} {}{}\n", row["line"], row["col"], row["text"].as_str().unwrap(), if row["test"] == true { " [test]" } else { "" }));
    }
    if omitted > 0 {
        out.push_str(&format!("... {} item(s) omitted\n", omitted));
    }
    Ok(out)
}
