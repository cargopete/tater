//! Conservative SMT contract checking. Unsupported expressions retain their runtime checks.
use crate::ast::*;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    io::Write,
    process::{Command, Stdio},
    time::Instant,
};

#[derive(Serialize)]
pub struct Report {
    pub function: String,
    pub kind: &'static str,
    pub index: usize,
    pub status: &'static str,
    pub reason: String,
    pub counterexample: Option<serde_json::Value>,
    pub elapsed_ms: f64,
}
#[derive(Clone)]
enum Term {
    Scalar(String),
    Record(BTreeMap<String, Term>),
}
impl Term {
    fn scalar(self) -> Option<String> {
        if let Self::Scalar(s) = self {
            Some(s)
        } else {
            None
        }
    }
}
fn bounds(s: &str) -> String {
    format!("(and (<= (- 9223372036854775808) {s}) (<= {s} 9223372036854775807))")
}
fn expr(e: &Expr, env: &BTreeMap<String, Term>, safe: &mut Vec<String>) -> Option<Term> {
    let scalar = |s| Some(Term::Scalar(s));
    match &e.kind {
        ExprKind::Int(n) => scalar(if *n < 0 { format!("(- {})", n.unsigned_abs()) } else { n.to_string() }),
        ExprKind::Bool(b) => scalar(b.to_string()),
        ExprKind::Var(n) => env.get(n).cloned(),
        ExprKind::Record(_, fields) => Some(Term::Record(fields.iter().map(|(n, e)| Some((n.clone(), expr(e, env, safe)?))).collect::<Option<_>>()?)),
        ExprKind::Field(e, n) => match expr(e, env, safe)? {
            Term::Record(r) => r.get(n).cloned(),
            _ => None,
        },
        ExprKind::Unary(op, e) => {
            let a = expr(e, env, safe)?.scalar()?;
            let s = format!("({} {a})", if *op == UnOp::Neg { "-" } else { "not" });
            if *op == UnOp::Neg {
                safe.push(bounds(&s));
            }
            scalar(s)
        }
        ExprKind::Binary(op, a, b) => {
            let a = expr(a, env, safe)?.scalar()?;
            let mut rhs = Vec::new();
            let b = expr(b, env, &mut rhs)?.scalar()?;
            for s in rhs {
                safe.push(match op {
                    BinOp::And => format!("(=> {a} {s})"),
                    BinOp::Or => format!("(=> (not {a}) {s})"),
                    _ => s,
                });
            }
            let operator = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Eq => "=",
                BinOp::Ne => "distinct",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::And => "and",
                BinOp::Or => "or",
                BinOp::Div => return None,
            };
            let s = format!("({operator} {a} {b})");
            if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) {
                safe.push(bounds(&s));
            }
            scalar(s)
        }
        ExprKind::If(c, a, b) => {
            let c = expr(c, env, safe)?.scalar()?;
            let mut sa = Vec::new();
            let mut sb = Vec::new();
            let a = expr(a, env, &mut sa)?.scalar()?;
            let b = expr(b, env, &mut sb)?.scalar()?;
            safe.extend(sa.into_iter().map(|s| format!("(=> {c} {s})")));
            safe.extend(sb.into_iter().map(|s| format!("(=> (not {c}) {s})")));
            scalar(format!("(ite {c} {a} {b})"))
        }
        ExprKind::Block(stmts, last) => {
            let mut env = env.clone();
            for s in stmts {
                match s {
                    Stmt::Let(n, _, e, _) => {
                        let v = expr(e, &env, safe)?;
                        env.insert(n.clone(), v);
                    }
                    Stmt::Expr(e) => {
                        expr(e, &env, safe)?;
                    }
                }
            }
            expr(last, &env, safe)
        }
        _ => None,
    }
}
fn param(ty: &TypeExpr, items: &[Item], declarations: &mut String, names: &mut Vec<String>, depth: usize) -> Option<Term> {
    if depth > 16 || !ty.args.is_empty() {
        return None;
    }
    if matches!(ty.name.as_str(), "Int" | "Bool") {
        let n = format!("p{}", names.len());
        names.push(n.clone());
        declarations.push_str(&format!("(declare-const {n} {})\n", ty.name));
        if ty.name == "Int" {
            declarations.push_str(&format!("(assert {})\n", bounds(&n)));
        }
        return Some(Term::Scalar(n));
    }
    let fields = items.iter().find_map(|i| match i {
        Item::Type(t) if t.name == ty.name => match &t.body {
            TypeBody::Record(f) => Some(f),
            _ => None,
        },
        _ => None,
    })?;
    Some(Term::Record(fields.iter().map(|f| Some((f.name.clone(), param(&f.ty, items, declarations, names, depth + 1)?))).collect::<Option<_>>()?))
}
fn solve(declarations: &str, assertions: &[String], names: &[String]) -> Option<(bool, String)> {
    let mut child = Command::new("z3").args(["-in", "-T:2"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut script = format!("(set-option :timeout 1500)\n{declarations}");
    for s in assertions {
        script.push_str(&format!("(assert {s})\n"));
    }
    script.push_str("(check-sat)\n");
    if !names.is_empty() {
        script.push_str(&format!("(get-value ({}))\n", names.join(" ")));
    }
    let written = child.stdin.take()?.write_all(script.as_bytes()).is_ok();
    let out = child.wait_with_output().ok()?;
    if !written {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?;
    match s.lines().next()? {
        "unsat" => Some((false, String::new())),
        "sat" => Some((true, s.lines().skip(1).collect::<Vec<_>>().join("\n"))),
        _ => None,
    }
}
fn model(text: &str, env: &BTreeMap<String, Term>) -> Option<serde_json::Value> {
    let spaced = text.replace('(', " ( ").replace(')', " ) ");
    let mut tokens = spaced.split_whitespace();
    let mut values = BTreeMap::new();
    if tokens.next()? != "(" {
        return None;
    }
    loop {
        match tokens.next()? {
            ")" => break,
            "(" => {
                let name = tokens.next()?.to_string();
                let value = match tokens.next()? {
                    "true" => serde_json::Value::Bool(true),
                    "false" => serde_json::Value::Bool(false),
                    "(" => {
                        if tokens.next()? != "-" {
                            return None;
                        }
                        let magnitude: u64 = tokens.next()?.parse().ok()?;
                        let n = i64::try_from(-(magnitude as i128)).ok()?;
                        if tokens.next()? != ")" {
                            return None;
                        }
                        serde_json::json!(n)
                    }
                    n => serde_json::json!(n.parse::<i64>().ok()?),
                };
                if tokens.next()? != ")" {
                    return None;
                }
                values.insert(name, value);
            }
            _ => return None,
        }
    }
    if tokens.next().is_some() {
        return None;
    }
    fn decode(term: &Term, values: &BTreeMap<String, serde_json::Value>) -> Option<serde_json::Value> {
        match term {
            Term::Scalar(n) => values.get(n).cloned(),
            Term::Record(fields) => Some(serde_json::Value::Object(fields.iter().map(|(n, t)| Some((n.clone(), decode(t, values)?))).collect::<Option<_>>()?)),
        }
    }
    Some(serde_json::Value::Object(env.iter().map(|(n, t)| Some((n.clone(), decode(t, &values)?))).collect::<Option<_>>()?))
}
pub fn prove(items: &[Item]) -> Vec<Report> {
    let mut reports = Vec::new();
    for f in items.iter().filter_map(|i| if let Item::Fn(f) = i { Some(f) } else { None }) {
        let mut declarations = String::new();
        let mut names = Vec::new();
        let env: Option<BTreeMap<_, _>> = f.params.iter().map(|p| Some((p.name.clone(), param(&p.ty, items, &mut declarations, &mut names, 0)?))).collect();
        for (kind, contracts) in [("requires", &f.requires), ("ensures", &f.ensures)] {
            for (index, c) in contracts.iter().enumerate() {
                let start = Instant::now();
                let mut r = Report {
                    function: f.name.clone(),
                    kind,
                    index: index + 1,
                    status: "run-time",
                    reason: "unsupported expression or solver unavailable/unknown".into(),
                    counterexample: None,
                    elapsed_ms: 0.0,
                };
                let attempt = (|| {
                    let input_env = env.clone()?;
                    let mut env = input_env.clone();
                    let mut assumptions = Vec::new();
                    // Earlier preconditions must succeed before this contract is reached.
                    let preceding = if kind == "requires" { index } else { f.requires.len() };
                    for req in f.requires.iter().take(preceding) {
                        let v = expr(req, &env, &mut assumptions)?.scalar()?;
                        assumptions.push(v);
                    }
                    if kind == "ensures" {
                        let mut body_safe = Vec::new();
                        let v = expr(&f.body, &env, &mut body_safe)?;
                        let mut bad = assumptions.clone();
                        bad.push(format!("(not (and true {}))", body_safe.join(" ")));
                        if !matches!(solve(&declarations, &bad, &names), Some((false, _))) {
                            return None;
                        }
                        assumptions.extend(body_safe);
                        env.insert("result".into(), v);
                        for prev in f.ensures.iter().take(index) {
                            let v = expr(prev, &env, &mut assumptions)?.scalar()?;
                            assumptions.push(v);
                        }
                    }
                    let mut safe = Vec::new();
                    let value = expr(c, &env, &mut safe)?.scalar()?;
                    if kind == "requires" {
                        let mut feasible = assumptions.clone();
                        feasible.extend(safe.clone());
                        feasible.push(value.clone());
                        if let Some((false, _)) = solve(&declarations, &feasible, &names) {
                            return Some(("refuted", "requires cannot hold".into(), None));
                        }
                    }
                    // Overflow is an execution error, never a proof by vacuity.
                    let mut bad = assumptions.clone();
                    bad.push(format!("(not (and true {}))", safe.join(" ")));
                    if !matches!(solve(&declarations, &bad, &names), Some((false, _))) {
                        return None;
                    }
                    assumptions.extend(safe);
                    assumptions.push(format!("(not {value})"));
                    match solve(&declarations, &assumptions, &names)? {
                        (false, _) => Some(("proven", "valid for all inputs reaching this contract".into(), None)),
                        (true, m) => Some((
                            "refuted",
                            "counterexample inputs".into(),
                            Some(if names.is_empty() { serde_json::json!({}) } else { model(&m, &input_env)? }),
                        )),
                    }
                })();
                if let Some((status, reason, counterexample)) = attempt {
                    r.status = status;
                    r.reason = reason;
                    r.counterexample = counterexample;
                }
                r.elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
                reports.push(r);
            }
        }
    }
    reports
}

#[cfg(test)]
mod tests {
    use super::*;
    fn checked(src: &str) -> Vec<Report> {
        let (items, diagnostics) = crate::check_source(src);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        prove(&items.unwrap())
    }
    #[test]
    fn records_and_guarded_overflow() {
        if Command::new("z3").arg("-version").output().is_err() {
            return;
        }
        let r = checked("type Boxed = { value: Int } fn f(x: Boxed) -> Int ensures result == x.value { x.value }");
        assert_eq!(r[0].status, "proven");
        let r = checked("fn f(x: Int) -> Int ensures x == 9223372036854775807 || x + 1 > x { x }");
        assert_eq!(r[0].status, "proven");
    }
    #[test]
    fn overflow_is_not_an_unbounded_integer_proof() {
        if Command::new("z3").arg("-version").output().is_err() {
            return;
        }
        let r = checked("fn f(x: Int) -> Int ensures result > x { x + 1 }");
        assert_eq!(r[0].status, "run-time");
    }
    #[test]
    fn proves_and_rejects_impossible_requires() {
        if Command::new("z3").arg("-version").output().is_err() {
            return;
        }
        let r = checked("fn f(x: Int) -> Int ensures result == x { x } fn g(x: Int) -> Int requires x > 10 && x < 5 { x }");
        assert_eq!(r[0].status, "proven");
        assert_eq!(r[1].reason, "requires cannot hold");
    }
    #[test]
    fn refutation_reaches_the_contract() {
        if Command::new("z3").arg("-version").output().is_err() {
            return;
        }
        let src = "fn f(x: Bool) -> Bool ensures result { x }";
        let (items, diagnostics) = crate::check_source(src);
        assert!(diagnostics.is_empty());
        let items = items.unwrap();
        let r = prove(&items);
        assert_eq!(r[0].status, "refuted");
        let input = r[0].counterexample.as_ref().unwrap()["x"].as_bool().unwrap();
        assert!(!input);
        assert!(crate::interp::Interp::new(src, &items).call_named("f", vec![crate::interp::Value::Bool(input)]).is_err());
    }
}
