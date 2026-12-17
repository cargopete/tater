//! `tato eval`: scores a function over the cases of an `eval` item, by equality.

use crate::ast::*;
use crate::diag::Diag;
use crate::host::Host;
use crate::interp::{Interp, Value};
use crate::schema;
use serde_json::{json, Value as Json};

pub struct CaseResult {
    pub index: usize,
    pub input: Value,
    pub expected: Option<Value>,
    pub actual: Option<Value>,
    /// Requests made to the host for this case, retries included.
    pub attempts: usize,
    /// Set when the case could not be run to a value: the code and the full message.
    pub error: Option<Diag>,
}

impl CaseResult {
    pub fn passed(&self) -> bool {
        self.error.is_none() && self.actual == self.expected
    }
}

pub struct EvalResult {
    pub name: String,
    pub run: String,
    pub cases: Vec<CaseResult>,
    /// The threshold, in percent.
    pub pass: i64,
}

impl EvalResult {
    pub fn passed(&self) -> usize {
        self.cases.iter().filter(|c| c.passed()).count()
    }
    /// 100 * passed >= pass * total, so there is no rounding to argue about.
    pub fn ok(&self) -> bool {
        100 * self.passed() as i64 >= self.pass * self.cases.len() as i64
    }
    pub fn percent(&self) -> f64 {
        if self.cases.is_empty() {
            0.0
        } else {
            100.0 * self.passed() as f64 / self.cases.len() as f64
        }
    }
}

/// Runs every `eval` of a file that checked clean. `host` answers its `extern fn`s, or serves them from a journal.
pub fn run_evals(src: &str, items: &[Item], host: Option<&Host>) -> Vec<EvalResult> {
    let mut out = vec![];
    for it in items {
        let Item::Eval(e) = it else { continue };
        let (Some((run, run_at)), Some((cases, _)), Some(Expr { kind: ExprKind::Int(pass), .. })) = (e.run(), e.cases(), e.pass()) else { continue };
        let mut results = vec![];
        for (index, c) in cases.iter().enumerate() {
            let mut i = Interp::new(src, items);
            i.host = host;
            let before = host.map_or(0, Host::calls);
            let evaluated = i.eval_closed(&c.input).and_then(|input| i.eval_closed(&c.expected).map(|expected| (input, expected)));
            let (input, expected) = match evaluated {
                Ok(v) => v,
                Err(d) => {
                    results.push(CaseResult { index: index + 1, input: Value::Unit, expected: None, actual: None, attempts: 0, error: Some(d) });
                    continue;
                }
            };
            let ran = i.call_by_name(run, vec![input.clone()], run_at);
            let attempts = host.map_or(0, Host::calls) - before;
            let (actual, error) = match ran {
                Ok(v) => (Some(v), None),
                Err(d) => (None, Some(d)),
            };
            results.push(CaseResult { index: index + 1, input, expected: Some(expected), actual, attempts, error });
        }
        out.push(EvalResult { name: e.name.clone(), run: run.to_string(), cases: results, pass: *pass });
    }
    out
}

fn plural(n: usize) -> String {
    format!("{} attempt{}", n, if n == 1 { "" } else { "s" })
}

/// One line per case, then the aggregate.
pub fn render(r: &EvalResult) -> String {
    let mut out = String::new();
    for c in &r.cases {
        let tries = if c.attempts > 0 { format!(" ({})", plural(c.attempts)) } else { String::new() };
        let line = match (&c.error, &c.expected, &c.actual) {
            (Some(d), _, _) => format!("ERROR {}: {}", d.code, d.message),
            (None, Some(want), Some(got)) if want != got => format!("FAIL: input {}, expected {}, got {}", c.input.debug(), want.debug(), got.debug()),
            _ => "ok".to_string(),
        };
        out.push_str(&format!("eval \"{}\": case {} {}{}\n", r.name, c.index, line, if c.passed() { tries } else { String::new() }));
    }
    out.push_str(&format!(
        "eval \"{}\": {}/{} passed ({:.0}%), needs {}%: {}\n",
        r.name,
        r.passed(),
        r.cases.len(),
        r.percent(),
        r.pass,
        if r.ok() { "ok" } else { "FAILED" }
    ));
    out
}

pub fn to_json(r: &EvalResult) -> Json {
    let cases: Vec<Json> = r
        .cases
        .iter()
        .map(|c| {
            let mut o = json!({"case": c.index, "pass": c.passed(), "attempts": c.attempts, "input": schema::encode(&c.input)});
            if let Some(v) = &c.expected {
                o["expected"] = schema::encode(v);
            }
            if let Some(v) = &c.actual {
                o["actual"] = schema::encode(v);
            }
            if let Some(d) = &c.error {
                o["error"] = json!({"code": d.code, "message": d.message});
            }
            o
        })
        .collect();
    json!({"eval": r.name, "run": r.run, "passed": r.passed(), "total": r.cases.len(), "percent": r.percent(), "pass": r.pass, "ok": r.ok(), "cases": cases})
}
