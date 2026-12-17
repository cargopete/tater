//! tato: a small agent-first language. Checker, interpreter, JIT, test runner, human view and fixer.

pub mod ast;
pub mod check;
pub mod diag;
pub mod explain;
pub mod fix;
pub mod grammar;
pub mod interp;
#[cfg(feature = "jit")]
pub mod jit;
pub mod lexer;
pub mod mcp;
pub mod parser;
mod recover;
mod repair;
pub mod schema;
#[cfg(feature = "tots")]
pub mod tots;
pub mod view;

use diag::{Applicability, Diag};

/// Parse + check. Returns the AST (if it parsed) and sorted diagnostics, each with its fixes best first.
pub fn check_source(src: &str) -> (Option<Vec<ast::Item>>, Vec<Diag>) {
    match parser::parse(src) {
        Err(_) => (None, recover::diagnose(src, None)),
        Ok(items) => {
            let found = check::check(src, &items);
            let d = if found.is_empty() { found } else { recover::diagnose(src, Some(found)) };
            (Some(items), d)
        }
    }
}

/// `tato check --json` output for a source string.
pub fn check_json(file: &str, src: &str) -> String {
    let (_, d) = check_source(src);
    diag::render_json(&d, file, src)
}

/// Applies safe fixes until none remain. Returns the new source and how many edits that took.
pub fn fix_source(src: &str) -> (String, usize) {
    let (out, log) = fix::fix(src, Applicability::Safe);
    (out, log.iter().map(|a| a.edits).sum())
}

/// One step of a line diff: `' '` kept, `'-'` only in `a`, `'+'` only in `b`; with the line and its number in its own text.
fn diff_ops<'a>(x: &[&'a str], y: &[&'a str], del_first: bool) -> Vec<(char, &'a str, usize)> {
    let (n, m) = (x.len(), y.len());
    let mut l = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            l[i][j] = if x[i] == y[j] { l[i + 1][j + 1] + 1 } else { l[i + 1][j].max(l[i][j + 1]) };
        }
    }
    let mut out = vec![];
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && x[i] == y[j] {
            out.push((' ', x[i], i + 1));
            i += 1;
            j += 1;
        } else if j < m && (i == n || if del_first { l[i][j + 1] > l[i + 1][j] } else { l[i][j + 1] >= l[i + 1][j] }) {
            out.push(('+', y[j], j + 1));
            j += 1;
        } else {
            out.push(('-', x[i], i + 1));
            i += 1;
        }
    }
    out
}

/// Minimal line diff (LCS) for `tato fix --dry-run`.
pub fn line_diff(file: &str, a: &str, b: &str) -> String {
    let (x, y): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let mut out = format!("--- {}\n+++ {} (fixed)\n", file, file);
    for (op, line, n) in diff_ops(&x, &y, false) {
        if op != ' ' {
            out.push_str(&format!("@@ line {} @@\n{}{}\n", n, op, line));
        }
    }
    out
}

/// Every line of both, prefixed `-` (only in `a`), `+` (only in `b`) or a space (in both); no trailing newline.
pub fn diff_lines(a: &str, b: &str) -> String {
    let (x, y): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    diff_ops(&x, &y, true).iter().map(|(op, line, _)| format!("{}{}", op, line)).collect::<Vec<_>>().join("\n")
}

/// Applies `--update`'s edits. Fails if one snapshot call would be given two different values.
pub fn apply_snapshots(src: &str, edits: &[interp::SnapshotEdit]) -> Result<String, String> {
    let mut sorted: Vec<&interp::SnapshotEdit> = edits.iter().collect();
    sorted.sort_by_key(|e| (e.start, e.end));
    if let Some(w) = sorted.windows(2).find(|w| w[0].start == w[1].start && w[0].end == w[1].end) {
        let lm = diag::LineMap::new(src);
        let (line, _) = lm.line_col(w[0].at);
        return Err(format!(
            "the snapshot at line {} would get two different values ({} and {}); it is reached with different arguments",
            line, w[0].new, w[1].new
        ));
    }
    let mut out = src.to_string();
    for e in sorted.iter().rev() {
        out.replace_range(e.start..e.end, &e.text);
    }
    Ok(out)
}

pub struct TestOutcome {
    pub name: String,
    pub result: Result<(), Diag>,
}

/// Run every `test` block (contracts enabled). Assumes the program checked clean.
pub fn run_tests(src: &str, items: &[ast::Item]) -> Vec<TestOutcome> {
    run_tests_with(src, items, None)
}

/// As `run_tests`, with compiled functions for the interpreter to use.
pub fn run_tests_with(src: &str, items: &[ast::Item], native: Option<&dyn interp::Native>) -> Vec<TestOutcome> {
    run_tests_update(src, items, native, false).0
}

/// As `run_tests_with`. With `update`, a `snapshot` that does not match passes, and the rewrite that would fix it is returned.
pub fn run_tests_update(src: &str, items: &[ast::Item], native: Option<&dyn interp::Native>, update: bool) -> (Vec<TestOutcome>, Vec<interp::SnapshotEdit>) {
    let (mut out, mut edits) = (vec![], vec![]);
    for it in items {
        if let ast::Item::Test(t) = it {
            let mut i = interp::Interp::new(src, items);
            i.native = native;
            i.update = update;
            out.push(TestOutcome { name: t.name.clone(), result: i.run_test(t) });
            for e in i.snapshots {
                if !edits.contains(&e) {
                    edits.push(e);
                }
            }
        }
    }
    (out, edits)
}

/// `tools/list`-shaped descriptors for every `tool` in a checked program.
pub fn tool_schemas(items: &[ast::Item]) -> serde_json::Value {
    let types = schema::Types::new(items);
    let tools: Vec<serde_json::Value> = tools(items).map(|f| types.tool_descriptor(f)).collect();
    serde_json::json!({ "tools": tools })
}

pub fn tools(items: &[ast::Item]) -> impl Iterator<Item = &ast::FnDecl> {
    items.iter().filter_map(|it| match it {
        ast::Item::Fn(f) if f.tool => Some(f),
        _ => None,
    })
}

pub enum ToolResult {
    Ok(serde_json::Value),
    /// The tool returned `Err(e)`; this is `e`, encoded.
    Err(serde_json::Value),
}

pub struct ToolCall {
    pub result: Result<ToolResult, Diag>,
    /// What the tool printed through `io` and the host stubs, kept apart from the JSON result.
    pub output: Vec<String>,
}

/// Decode `input` (a JSON object of arguments), run the tool with contracts on, encode the result.
/// Bad input is E0703; contract and runtime failures are the usual E04xx diagnostics.
pub fn call_tool(src: &str, items: &[ast::Item], tool: &ast::FnDecl, input: &str) -> ToolCall {
    let mut it = interp::Interp::new(src, items);
    let result = run_tool(&mut it, items, tool, input);
    ToolCall { result, output: it.output }
}

fn run_tool(it: &mut interp::Interp, items: &[ast::Item], tool: &ast::FnDecl, input: &str) -> Result<ToolResult, Diag> {
    let invalid = |msg: String| Diag::new("E0703", tool.name_span, format!("invalid input for tool `{}` {}", tool.name, msg));
    let json: serde_json::Value = serde_json::from_str(input).map_err(|e| invalid(format!("at `$`: not valid JSON ({})", e)))?;
    let Some(obj) = json.as_object() else {
        return Err(invalid("at `$`: expected an object of named arguments".to_string()));
    };
    if let Some(k) = obj.keys().find(|k| !tool.params.iter().any(|p| p.name == **k)) {
        return Err(invalid(format!("at `$`: `{}` takes no parameter `{}`", tool.name, k)));
    }
    let types = schema::Types::new(items);
    let mut args = vec![];
    for p in &tool.params {
        let path = format!("$.{}", p.name);
        let v = match obj.get(&p.name) {
            Some(j) => types.decode(&p.ty, j, &path),
            None if p.ty.name == "Option" => Ok(interp::Value::Variant("None".into(), vec![])),
            None => Err(format!("at `$`: missing parameter `{}`", p.name)),
        };
        args.push(v.map_err(invalid)?);
    }
    let v = it.call_named(&tool.name, args)?;
    Ok(match (tool.ret.name.as_str(), &v) {
        ("Result", interp::Value::Variant(n, x)) if n == "Ok" => ToolResult::Ok(schema::encode(&x[0])),
        ("Result", interp::Value::Variant(n, x)) if n == "Err" => ToolResult::Err(schema::encode(&x[0])),
        _ => ToolResult::Ok(schema::encode(&v)),
    })
}
