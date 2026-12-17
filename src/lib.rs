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

/// Minimal line diff (LCS) for `tato fix --dry-run`.
pub fn line_diff(file: &str, a: &str, b: &str) -> String {
    let x: Vec<&str> = a.lines().collect();
    let y: Vec<&str> = b.lines().collect();
    let (n, m) = (x.len(), y.len());
    let mut l = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            l[i][j] = if x[i] == y[j] { l[i + 1][j + 1] + 1 } else { l[i + 1][j].max(l[i][j + 1]) };
        }
    }
    let mut out = format!("--- {}\n+++ {} (fixed)\n", file, file);
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && x[i] == y[j] {
            i += 1;
            j += 1;
        } else if j < m && (i == n || l[i][j + 1] >= l[i + 1][j]) {
            out.push_str(&format!("@@ line {} @@\n+{}\n", j + 1, y[j]));
            j += 1;
        } else {
            out.push_str(&format!("@@ line {} @@\n-{}\n", i + 1, x[i]));
            i += 1;
        }
    }
    out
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
    let mut out = vec![];
    for it in items {
        if let ast::Item::Test(t) = it {
            let mut i = interp::Interp::new(src, items);
            i.native = native;
            out.push(TestOutcome { name: t.name.clone(), result: i.run_test(t) });
        }
    }
    out
}

/// What a fault run of one test found.
pub struct FaultReport {
    pub test: String,
    /// Every effect call the unfaulted test made, in order; call numbers are positions here, from 1.
    pub calls: Vec<interp::EffectCall>,
    /// The faulted runs, as `(call number, failure)`. Only a broken contract or a run-time error counts.
    pub failures: Vec<(usize, Diag)>,
}

/// A fault run fails on a broken contract or a run-time error. The test's own `assert`s describe the happy path, and a
/// `?` in the test just passes the injected `Err` on, so neither counts.
fn is_defect(d: &Diag) -> bool {
    !matches!(d.code, "E0405" | "E0407")
}

/// Runs `t` once to count its effect calls, then again for each call that can return `Err`, failing that call.
/// With `only`, runs just that call's fault and reports no other. Faults run on the interpreter, never native code.
pub fn run_faults(src: &str, items: &[ast::Item], t: &ast::Test, only: Option<usize>) -> FaultReport {
    let mut base = interp::Interp::new(src, items);
    let _ = base.run_test(t);
    let calls = base.effect_calls;
    let mut failures = vec![];
    for (i, c) in calls.iter().enumerate() {
        let n = i + 1;
        if !c.can_fail || only.is_some_and(|o| o != n) {
            continue;
        }
        let mut it = interp::Interp::new(src, items);
        it.fault_at = Some(n);
        if let Err(d) = it.run_test(t) {
            if is_defect(&d) {
                failures.push((n, d));
            }
        }
    }
    FaultReport { test: t.name.clone(), calls, failures }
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
