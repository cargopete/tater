//! tato: a small agent-first language. Checker, interpreter, JIT, test runner, human view and fixer.

pub mod ast;
pub mod check;
pub mod diag;
pub mod explain;
pub mod interp;
#[cfg(feature = "jit")]
pub mod jit;
pub mod lexer;
pub mod parser;
#[cfg(feature = "tots")]
pub mod tots;
pub mod view;

use diag::{Applicability, Diag};

/// Parse + check. Returns the AST (if it parsed) and sorted diagnostics.
pub fn check_source(src: &str) -> (Option<Vec<ast::Item>>, Vec<Diag>) {
    match parser::parse(src) {
        Err(d) => (None, vec![d]),
        Ok(items) => {
            let d = check::check(src, &items);
            (Some(items), d)
        }
    }
}

/// `tato check --json` output for a source string.
pub fn check_json(file: &str, src: &str) -> String {
    let (_, d) = check_source(src);
    diag::render_json(&d, file, src)
}

/// Apply every `safe` fix once (non-overlapping edits only). Returns the new source and how many edits applied.
pub fn apply_safe_fixes_once(src: &str, diags: &[Diag]) -> (String, usize) {
    let mut edits: Vec<&diag::Edit> =
        diags.iter().flat_map(|d| d.fixes.iter()).filter(|f| f.applicability == Applicability::Safe).flat_map(|f| f.edits.iter()).collect();
    edits.sort_by_key(|e| (e.span.start, e.span.end));
    let mut out = String::new();
    let mut pos = 0;
    let mut n = 0;
    let mut last_insert_at: Option<usize> = None;
    for e in edits {
        if e.span.start < pos || last_insert_at == Some(e.span.start) {
            continue; // overlaps an edit already taken; picked up on the next round
        }
        out.push_str(&src[pos..e.span.start]);
        out.push_str(&e.insert);
        pos = e.span.end;
        last_insert_at = Some(e.span.start);
        n += 1;
    }
    out.push_str(&src[pos..]);
    (out, n)
}

/// Apply safe fixes until none remain (at most 16 rounds).
pub fn fix_source(src: &str) -> (String, usize) {
    let mut cur = src.to_string();
    let mut total = 0;
    for _ in 0..16 {
        let (_, d) = check_source(&cur);
        let (next, n) = apply_safe_fixes_once(&cur, &d);
        if n == 0 {
            break;
        }
        total += n;
        cur = next;
    }
    (cur, total)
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
