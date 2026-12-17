//! tato: a small agent-first language. Checker, interpreter, JIT, test runner, human view and fixer.
//!
//! # Library API (unstable until 1.0)
//!
//! The functions below embed the checker, fixer, interpreter and tool runner in a Rust program
//! without the CLI. They are **unstable until 1.0**: names, signatures and return types may
//! change in 0.x releases. The stable interface is the `tato` CLI and its NDJSON diagnostics;
//! [`check_json`] returns exactly what `tato check --json` prints.
//!
//! The usual flow is:
//!
//! ```
//! let src = "fn add(a: Int, b: Int) -> Int { a + b }";
//! let (items, diags) = tato::check_source(src);
//! assert!(diags.is_empty());
//! let items = items.expect("source parses");
//! // Run the program's `test` blocks, then inspect or call its `tool`s.
//! let _results = tato::run_tests(src, &items);
//! ```
//!
//! | Function | Does |
//! |---|---|
//! | [`check_source`] | parse + check; returns the AST (if it parsed) and diagnostics with fixes |
//! | [`check_json`] | `tato check --json` NDJSON for a source string |
//! | [`fix_source`] | apply safe fixes until none remain |
//! | [`line_diff`] | minimal line diff, as `tato fix --dry-run` prints |
//! | [`run_tests`], [`run_tests_with`] | run every `test` block, optionally with compiled functions |
//! | [`tool_schemas`], [`tools`] | `tools/list`-shaped JSON Schema descriptors for `tool` items |
//! | [`call_tool`] | decode JSON arguments, run a tool with contracts on, encode the result |
//!
//! Other languages call the C ABI in [`ffi`] (feature `ffi`), which also builds for WebAssembly
//! with the `wasm` feature. See `examples/embed/` and the Embedding section of `README.md`.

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

#[cfg(feature = "ffi")]
pub mod ffi;

use diag::{Applicability, Diag};

/// Parse + check. Returns the AST (if it parsed) and sorted diagnostics, each with its fixes best first.
///
/// Unstable until 1.0. The diagnostics are the same ones `tato check` prints; use [`check_json`]
/// for the NDJSON form.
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

/// `tato check --json` output for a source string, reporting `file` as the file name.
///
/// Returns NDJSON: one diagnostic per line, then a summary line. Unstable until 1.0.
///
/// ```
/// let out = tato::check_json("bad.tato", "fn f() -> Int { true }");
/// assert!(out.contains("\"code\":\"E0201\""));
/// assert!(out.ends_with("\"ok\":false}}\n"));
/// ```
pub fn check_json(file: &str, src: &str) -> String {
    let (_, d) = check_source(src);
    diag::render_json(&d, file, src)
}

/// Applies safe fixes until none remain. Returns the new source and how many edits that took.
///
/// Unstable until 1.0.
pub fn fix_source(src: &str) -> (String, usize) {
    let (out, log) = fix::fix(src, Applicability::Safe);
    (out, log.iter().map(|a| a.edits).sum())
}

/// Minimal line diff (LCS), in the format `tato fix --dry-run` prints. Unstable until 1.0.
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

/// One `test` block's result, from [`run_tests`] or [`run_tests_with`].
///
/// Unstable until 1.0.
pub struct TestOutcome {
    /// The test's name, as written after `test`.
    pub name: String,
    /// `Ok(())` when every assertion held, otherwise the first failing runtime diagnostic.
    pub result: Result<(), Diag>,
}

/// Run every `test` block (contracts enabled). Assumes the program checked clean.
///
/// Unstable until 1.0.
pub fn run_tests(src: &str, items: &[ast::Item]) -> Vec<TestOutcome> {
    run_tests_with(src, items, None)
}

/// As [`run_tests`], with compiled functions for the interpreter to use (`tato test --jit`).
///
/// Pass `None` for the interpreter alone. Unstable until 1.0.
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

/// `tools/list`-shaped descriptors for every `tool` in a checked program.
///
/// Unstable until 1.0.
pub fn tool_schemas(items: &[ast::Item]) -> serde_json::Value {
    let types = schema::Types::new(items);
    let tools: Vec<serde_json::Value> = tools(items).map(|f| types.tool_descriptor(f)).collect();
    serde_json::json!({ "tools": tools })
}

/// Every `tool` function in a checked program, in source order. Unstable until 1.0.
pub fn tools(items: &[ast::Item]) -> impl Iterator<Item = &ast::FnDecl> {
    items.iter().filter_map(|it| match it {
        ast::Item::Fn(f) if f.tool => Some(f),
        _ => None,
    })
}

/// A tool call's return value, JSON-encoded according to its return type.
///
/// Unstable until 1.0.
pub enum ToolResult {
    /// The tool returned `Ok(v)` (or a non-`Result` value).
    Ok(serde_json::Value),
    /// The tool returned `Err(e)`; this is `e`, encoded.
    Err(serde_json::Value),
}

/// The result of [`call_tool`]: the JSON value or a diagnostic, and what the tool printed.
///
/// Unstable until 1.0.
pub struct ToolCall {
    /// The encoded return value, or a bad-input/runtime/contract diagnostic.
    pub result: Result<ToolResult, Diag>,
    /// What the tool printed through `io` and the host stubs, kept apart from the JSON result.
    pub output: Vec<String>,
}

/// Decode `input` (a JSON object of arguments), run the tool with contracts on, encode the result.
/// Bad input is E0703; contract and runtime failures are the usual E04xx diagnostics.
///
/// Unstable until 1.0.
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
