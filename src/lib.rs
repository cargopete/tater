//! tato: a small agent-first language. Checker, interpreter, test runner, human view and fixer.

pub mod ast;
pub mod check;
pub mod diag;
pub mod explain;
pub mod fix;
pub mod grammar;
pub mod interp;
pub mod lexer;
pub mod parser;
mod recover;
mod repair;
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
    let mut out = vec![];
    for it in items {
        if let ast::Item::Test(t) = it {
            let mut i = interp::Interp::new(src, items);
            out.push(TestOutcome { name: t.name.clone(), result: i.run_test(t) });
        }
    }
    out
}
