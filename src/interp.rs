//! Tree-walking interpreter with runtime contract checks.

use crate::ast::*;
use crate::diag::{Diag, Edit, Fix, Span};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Bool(bool),
    Text(String),
    Unit,
    Record(String, Vec<(String, Value)>),
    Variant(String, Vec<Value>),
    List(Vec<Value>),
    Map(Vec<(Value, Value)>),
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Value::Int(i) => write!(f, "{}", i),
            Value::Bool(b) => write!(f, "{}", b),
            Value::Text(s) => write!(f, "{}", s),
            Value::Unit => write!(f, "()"),
            Value::Record(n, fs) => {
                let parts: Vec<String> = fs.iter().map(|(k, v)| format!("{}: {}", k, v.debug())).collect();
                write!(f, "{} {{ {} }}", n, parts.join(", "))
            }
            Value::Variant(n, args) => {
                if args.is_empty() {
                    write!(f, "{}", n)
                } else {
                    let parts: Vec<String> = args.iter().map(|v| v.debug()).collect();
                    write!(f, "{}({})", n, parts.join(", "))
                }
            }
            Value::Map(items) => write!(f, "{:?}", items),
            Value::List(items) => {
                let parts: Vec<String> = items.iter().map(|v| v.debug()).collect();
                write!(f, "[{}]", parts.join(", "))
            }
        }
    }
}

impl Value {
    /// Like Display, but quotes text.
    pub fn debug(&self) -> String {
        match self {
            Value::Text(s) => format!("{:?}", s),
            v => v.to_string(),
        }
    }
}

pub enum Ctrl {
    /// `?` hit an `Err`: unwind to the enclosing function or test.
    Propagate(Value),
    Fail(Diag),
}

type R = Result<Value, Ctrl>;

/// A call may be made with at most this many already active.
pub const MAX_DEPTH: usize = 10_000;

pub(crate) fn too_deep() -> String {
    format!("recursion is too deep (more than {} calls)", MAX_DEPTH)
}

/// Compiled functions the interpreter can call instead of evaluating them itself.
pub trait Native: Sync {
    /// Runs `name` with contracts on, or returns `None` if it is not compiled. `depth` is the number of calls already
    /// active, and `call_span` is where diagnostics about the call itself point.
    fn call(&self, name: &str, args: &[Value], depth: usize, call_span: Span) -> Option<Result<Value, Diag>>;
}

pub struct Interp<'a> {
    src: &'a str,
    fns: HashMap<String, &'a FnDecl>,
    machines: HashMap<String, &'a Machine>,
    pub output: Vec<String>,
    /// When true, host output is printed to stdout immediately.
    pub echo: bool,
    pub native: Option<&'a dyn Native>,
    depth: usize,
}

/// Deep recursion is the only loop in tato, so it runs on threads with a large stack. Untouched pages cost nothing.
pub(crate) const STACK: usize = 1 << 30;

fn big_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, f).expect("spawn interpreter thread").join().expect("interpreter thread panicked")
    })
}

fn fail(code: &'static str, span: Span, msg: impl Into<String>) -> Ctrl {
    Ctrl::Fail(Diag::new(code, span, msg))
}

impl<'a> Interp<'a> {
    pub fn new(src: &'a str, items: &'a [Item]) -> Interp<'a> {
        let mut fns = HashMap::new();
        let mut machines = HashMap::new();
        for it in items {
            match it {
                Item::Fn(f) => {
                    fns.insert(f.name.clone(), f);
                }
                Item::Machine(m) => {
                    machines.insert(m.name.clone(), m);
                }
                _ => {}
            }
        }
        Interp { src, fns, machines, output: vec![], echo: false, native: None, depth: 0 }
    }

    fn emit(&mut self, line: String) {
        if self.echo {
            println!("{}", line);
        }
        self.output.push(line);
    }

    /// Run `main`. Returns its value, or a diagnostic.
    pub fn run_main(&mut self) -> Result<Value, Diag> {
        big_stack(|| self.run_main_inner())
    }

    fn run_main_inner(&mut self) -> Result<Value, Diag> {
        let Some(f) = self.fns.get("main").copied() else {
            let gap = if self.src.is_empty() || self.src.ends_with('\n') { "\n" } else { "\n\n" };
            let add = vec![Edit::insert(self.src.len(), format!("{}fn main() -> Unit {{ () }}\n", gap))];
            let msg = "no `fn main()` to run; add `fn main() -> Unit { ... }`";
            return Err(Diag::error("E0210", Span::default(), msg, vec![Fix::suggested("add an empty `main`", add)]));
        };
        if !f.params.is_empty() {
            let (first, last) = (&f.params[0], &f.params[f.params.len() - 1]);
            let lets: String = f.params.iter().map(|p| format!(" let {}: {} = todo();", p.name, self.text(p.ty.span))).collect();
            let edits = vec![Edit::delete(first.span.to(last.ty.span)), Edit::insert(f.body.span.start + 1, lets)];
            let fix = Fix::suggested("give the parameters values inside `main`", edits);
            return Err(Diag::error("E0210", f.name_span, "`main` must take no parameters", vec![fix]));
        }
        match self.call_fn(f, vec![], f.name_span) {
            Ok(Value::Variant(n, args)) if n == "Err" => {
                Err(Diag::new("E0406", f.name_span, format!("`main` returned Err({})", args.first().map(|v| v.debug()).unwrap_or_default())))
            }
            Ok(v) => Ok(v),
            Err(Ctrl::Fail(d)) => Err(d),
            Err(Ctrl::Propagate(v)) => Err(Diag::new("E0406", f.name_span, format!("`main` returned Err({})", v.debug()))),
        }
    }

    /// Call fn `name` with decoded arguments, contracts on. The caller checks that it exists.
    pub fn call_named(&mut self, name: &str, args: Vec<Value>) -> Result<Value, Diag> {
        let f = self.fns[name];
        big_stack(|| match self.call_fn(f, args, f.name_span) {
            Ok(v) => Ok(v),
            Err(Ctrl::Fail(d)) => Err(d),
            Err(Ctrl::Propagate(v)) => Ok(Value::Variant("Err".into(), vec![v])),
        })
    }

    pub fn run_test(&mut self, t: &Test) -> Result<(), Diag> {
        big_stack(|| self.run_test_inner(t))
    }

    fn run_test_inner(&mut self, t: &Test) -> Result<(), Diag> {
        let mut env = vec![];
        match self.eval(&t.body, &mut env) {
            Ok(_) => Ok(()),
            Err(Ctrl::Fail(d)) => Err(d),
            Err(Ctrl::Propagate(v)) => Err(Diag::new("E0407", t.span, format!("test \"{}\" hit `?` on Err({})", t.name, v.debug()))),
        }
    }

    fn text(&self, s: Span) -> &str {
        &self.src[s.start..s.end]
    }

    fn call_fn(&mut self, f: &'a FnDecl, args: Vec<Value>, call_span: Span) -> R {
        if let Some(r) = self.native.and_then(|n| n.call(&f.name, &args, self.depth, call_span)) {
            return r.map_err(Ctrl::Fail);
        }
        if self.depth > MAX_DEPTH {
            return Err(fail("E0406", call_span, too_deep()));
        }
        let mut env: Vec<(String, Value)> = f.params.iter().map(|p| p.name.clone()).zip(args).collect();
        let shown: Vec<String> = env.iter().map(|(k, v)| format!("{} = {}", k, v.debug())).collect();
        for r in &f.requires {
            if self.eval(r, &mut env)? != Value::Bool(true) {
                let d = Diag::new("E0403", r.span, format!("contract `requires {}` of `{}` failed", self.text(r.span), f.name))
                    .note(format!("called here with {}", shown.join(", ")), call_span);
                return Err(Ctrl::Fail(d));
            }
        }
        self.depth += 1;
        let res = match self.eval(&f.body, &mut env) {
            Ok(v) => Ok(v),
            Err(Ctrl::Propagate(v)) => Ok(Value::Variant("Err".into(), vec![v])),
            Err(e) => Err(e),
        };
        self.depth -= 1;
        let res = res?;
        if !f.ensures.is_empty() {
            env.push(("result".into(), res.clone()));
            for en in &f.ensures {
                if self.eval(en, &mut env)? != Value::Bool(true) {
                    let d = Diag::new("E0404", en.span, format!("contract `ensures {}` of `{}` failed", self.text(en.span), f.name))
                        .note(format!("called here with {}; result = {}", shown.join(", "), res.debug()), call_span);
                    return Err(Ctrl::Fail(d));
                }
            }
        }
        Ok(res)
    }

    fn eval(&mut self, e: &Expr, env: &mut Vec<(String, Value)>) -> R {
        Ok(match &e.kind {
            ExprKind::Int(i) => Value::Int(*i),
            ExprKind::Str(s) => Value::Text(s.clone()),
            ExprKind::Bool(b) => Value::Bool(*b),
            ExprKind::Unit => Value::Unit,
            ExprKind::Var(n) => {
                env.iter().rev().find(|(k, _)| k == n).map(|(_, v)| v.clone()).ok_or_else(|| fail("E0406", e.span, format!("unbound name `{}`", n)))?
            }
            ExprKind::Upper(n) => Value::Variant(n.clone(), vec![]),
            ExprKind::Record(n, fields) => {
                let mut vs = vec![];
                for (k, fe) in fields {
                    vs.push((k.clone(), self.eval(fe, env)?));
                }
                vs.sort_by(|a, b| a.0.cmp(&b.0));
                Value::Record(n.clone(), vs)
            }
            ExprKind::Field(base, name) => {
                if let ExprKind::Upper(_) = &base.kind {
                    return Ok(Value::Variant(name.clone(), vec![]));
                }
                match self.eval(base, env)? {
                    Value::Record(_, fs) => fs.into_iter().find(|(k, _)| k == name).map(|(_, v)| v).ok_or_else(|| fail("E0406", e.span, "no such field"))?,
                    _ => return Err(fail("E0406", e.span, "field access on a non-record")),
                }
            }
            ExprKind::Try(inner) => match self.eval(inner, env)? {
                Value::Variant(n, mut a) if n == "Ok" => a.remove(0),
                Value::Variant(n, mut a) if n == "Err" => return Err(Ctrl::Propagate(a.remove(0))),
                _ => return Err(fail("E0406", e.span, "`?` on a non-Result")),
            },
            ExprKind::Unary(op, inner) => match (op, self.eval(inner, env)?) {
                (UnOp::Not, Value::Bool(b)) => Value::Bool(!b),
                (UnOp::Neg, Value::Int(i)) => Value::Int(i.checked_neg().ok_or_else(|| fail("E0406", e.span, "integer overflow"))?),
                _ => return Err(fail("E0406", e.span, "bad operand")),
            },
            ExprKind::Binary(op, l, r) => {
                let lv = self.eval(l, env)?;
                if *op == BinOp::And && lv == Value::Bool(false) {
                    return Ok(Value::Bool(false));
                }
                if *op == BinOp::Or && lv == Value::Bool(true) {
                    return Ok(Value::Bool(true));
                }
                let rv = self.eval(r, env)?;
                self.binop(*op, lv, rv, e.span)?
            }
            ExprKind::Fold(item, xs, acc, initial, body) => {
                let Value::List(xs) = self.eval(xs, env)? else {
                    return Err(fail("E0406", e.span, "fold requires a list"));
                };
                let mut value = self.eval(initial, env)?;
                let mark = env.len();
                for x in xs {
                    env.push((item.clone(), x));
                    env.push((acc.clone(), value));
                    let next = self.eval(body, env);
                    env.truncate(mark);
                    value = next?;
                }
                value
            }
            ExprKind::If(c, t, f) => {
                if self.eval(c, env)? == Value::Bool(true) {
                    self.eval(t, env)?
                } else {
                    self.eval(f, env)?
                }
            }
            ExprKind::Block(stmts, tail) => {
                let mark = env.len();
                for s in stmts {
                    match s {
                        Stmt::Let(n, _, v, _) => {
                            let val = self.eval(v, env)?;
                            env.push((n.clone(), val));
                        }
                        Stmt::Expr(x) => {
                            self.eval(x, env)?;
                        }
                    }
                }
                let v = self.eval(tail, env);
                env.truncate(mark);
                v?
            }
            ExprKind::List(items) => {
                let mut vs = vec![];
                for it in items {
                    vs.push(self.eval(it, env)?);
                }
                Value::List(vs)
            }
            ExprKind::Match(scrut, arms) => {
                let v = self.eval(scrut, env)?;
                for arm in arms {
                    match (&arm.pat, &v) {
                        (Pattern::Wild(_), _) => return self.eval(&arm.body, env),
                        (Pattern::Ctor(n, binds, _), Value::Variant(vn, args)) if n == vn => {
                            let mark = env.len();
                            for (b, a) in binds.iter().zip(args.iter()) {
                                if b != "_" {
                                    env.push((b.clone(), a.clone()));
                                }
                            }
                            let r = self.eval(&arm.body, env);
                            env.truncate(mark);
                            return r;
                        }
                        _ => {}
                    }
                }
                return Err(fail("E0406", e.span, format!("no match arm for {}", v)));
            }
            ExprKind::Call(callee, args) => return self.call(e, callee, args, env),
        })
    }

    fn binop(&self, op: BinOp, l: Value, r: Value, span: Span) -> R {
        use BinOp::*;
        let ov = || fail("E0406", span, "integer overflow");
        Ok(match (op, l, r) {
            (Add, Value::Int(a), Value::Int(b)) => Value::Int(a.checked_add(b).ok_or_else(ov)?),
            (Sub, Value::Int(a), Value::Int(b)) => Value::Int(a.checked_sub(b).ok_or_else(ov)?),
            (Mul, Value::Int(a), Value::Int(b)) => Value::Int(a.checked_mul(b).ok_or_else(ov)?),
            (Rem, Value::Int(_), Value::Int(0)) => return Err(fail("E0406", span, "remainder by zero")),
            (Rem, Value::Int(a), Value::Int(b)) => Value::Int(a.checked_rem(b).ok_or_else(ov)?),
            (Div, Value::Int(_), Value::Int(0)) => return Err(fail("E0406", span, "division by zero")),
            (Div, Value::Int(a), Value::Int(b)) => Value::Int(a.checked_div(b).ok_or_else(ov)?),
            (Add, Value::Text(a), Value::Text(b)) => Value::Text(a + &b),
            (Lt, Value::Int(a), Value::Int(b)) => Value::Bool(a < b),
            (Le, Value::Int(a), Value::Int(b)) => Value::Bool(a <= b),
            (Gt, Value::Int(a), Value::Int(b)) => Value::Bool(a > b),
            (Ge, Value::Int(a), Value::Int(b)) => Value::Bool(a >= b),
            (And | Or, _, b) => b,
            (Eq, a, b) => Value::Bool(a == b),
            (Ne, a, b) => Value::Bool(a != b),
            _ => return Err(fail("E0406", span, "bad operands")),
        })
    }

    fn call(&mut self, e: &Expr, callee: &Expr, args: &[Expr], env: &mut Vec<(String, Value)>) -> R {
        let mut vals = vec![];
        for a in args {
            vals.push(self.eval(a, env)?);
        }
        match &callee.kind {
            ExprKind::Var(n) => match n.as_str() {
                "assert" => {
                    if vals[0] != Value::Bool(true) {
                        return Err(fail("E0405", args[0].span, format!("assertion failed: {}", self.text(args[0].span))));
                    }
                    Ok(Value::Unit)
                }
                "is_err" => Ok(Value::Bool(matches!(&vals[0], Value::Variant(n, _) if n == "Err"))),
                "is_ok" => Ok(Value::Bool(matches!(&vals[0], Value::Variant(n, _) if n == "Ok"))),
                "todo" => Err(fail("E0406", e.span, "reached `todo()`")),
                _ => {
                    let f = *self.fns.get(n).ok_or_else(|| fail("E0406", e.span, "unknown function"))?;
                    self.call_fn(f, vals, e.span)
                }
            },
            ExprKind::Upper(n) => Ok(Value::Variant(n.clone(), vals)),
            ExprKind::Field(base, member) => match &base.kind {
                ExprKind::Upper(tn) => {
                    if let Some(m) = self.machines.get(tn) {
                        if member.starts_with(|c: char| c.is_ascii_lowercase()) {
                            let Value::Variant(state, _) = &vals[0] else { return Err(fail("E0406", e.span, "bad machine state")) };
                            return Ok(match m.trans.iter().find(|t| t.event == *member && t.from.0 == *state) {
                                Some(t) => Value::Variant("Ok".into(), vec![Value::Variant(t.to.0.clone(), vec![])]),
                                None => Value::Variant("Err".into(), vec![Value::Text(format!("{}: no transition `{}` from `{}`", tn, member, state))]),
                            });
                        }
                    }
                    Ok(Value::Variant(member.clone(), vals))
                }
                ExprKind::Var(ns) => self.host(e, ns, member, vals),
                _ => Err(fail("E0406", e.span, "not callable")),
            },
            _ => Err(fail("E0406", e.span, "not callable")),
        }
    }

    fn host(&mut self, e: &Expr, ns: &str, member: &str, mut vals: Vec<Value>) -> R {
        Ok(match (ns, member) {
            ("io", "print") => {
                self.emit(vals[0].to_string());
                Value::Unit
            }
            ("net", "post") => {
                self.emit(format!("[net.post stub] would POST {} to {}", vals[1].debug(), vals[0]));
                Value::Variant("Ok".into(), vec![Value::Unit])
            }
            ("time", "now") => {
                let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                Value::Int(secs as i64)
            }
            ("map", "empty") => Value::Map(vec![]),
            ("map", "get" | "put" | "remove" | "keys") => match &vals[0] {
                Value::Map(items) => {
                    let mut items = items.clone();
                    if member == "keys" {
                        Value::List(items.into_iter().map(|(k, _)| k).collect())
                    } else {
                        let at = items.iter().position(|(k, _)| k == &vals[1]);
                        match member {
                            "get" => match at {
                                Some(i) => Value::Variant("Some".into(), vec![items[i].1.clone()]),
                                None => Value::Variant("None".into(), vec![]),
                            },
                            "put" => {
                                if let Some(i) = at {
                                    items[i].1 = vals[2].clone();
                                } else {
                                    items.push((vals[1].clone(), vals[2].clone()));
                                }
                                Value::Map(items)
                            }
                            _ => {
                                if let Some(i) = at {
                                    items.remove(i);
                                }
                                Value::Map(items)
                            }
                        }
                    }
                }
                _ => return Err(fail("E0406", e.span, "bad map argument")),
            },
            ("list", "len") => match &vals[0] {
                Value::List(v) => Value::Int(v.len() as i64),
                _ => return Err(fail("E0406", e.span, "list.len on a non-list")),
            },
            ("list", "get") => match (&vals[0], &vals[1]) {
                (Value::List(v), Value::Int(i)) => match usize::try_from(*i).ok().and_then(|i| v.get(i)) {
                    Some(x) => Value::Variant("Some".into(), vec![x.clone()]),
                    None => Value::Variant("None".into(), vec![]),
                },
                _ => return Err(fail("E0406", e.span, "bad list.get")),
            },
            ("list", "push") => {
                let x = vals.pop().unwrap();
                match vals.pop() {
                    Some(Value::List(mut v)) => {
                        v.push(x);
                        Value::List(v)
                    }
                    _ => return Err(fail("E0406", e.span, "bad list.push")),
                }
            }
            ("list", "concat") => match (&vals[0], &vals[1]) {
                (Value::List(a), Value::List(b)) => Value::List(a.iter().chain(b).cloned().collect()),
                _ => return Err(fail("E0406", e.span, "bad list.concat")),
            },
            ("list", "slice") => match (&vals[0], &vals[1], &vals[2]) {
                (Value::List(xs), Value::Int(start), Value::Int(end)) => {
                    let a = (*start).max(0) as usize;
                    let b = (*end).max(0) as usize;
                    Value::List(xs.iter().skip(a).take(b.saturating_sub(a)).cloned().collect())
                }
                _ => return Err(fail("E0406", e.span, "bad list.slice")),
            },
            ("list", "set") => match (&vals[0], &vals[1], &vals[2]) {
                (Value::List(xs), Value::Int(i), x) => {
                    let mut xs = xs.clone();
                    match usize::try_from(*i).ok().and_then(|i| xs.get_mut(i)) {
                        Some(slot) => {
                            *slot = x.clone();
                            Value::Variant("Some".into(), vec![Value::List(xs)])
                        }
                        None => Value::Variant("None".into(), vec![]),
                    }
                }
                _ => return Err(fail("E0406", e.span, "bad list.set")),
            },
            ("list", "sort") => match &vals[0] {
                Value::List(xs) => {
                    let mut xs = xs.clone();
                    xs.sort_by(|a, b| match (a, b) {
                        (Value::Int(a), Value::Int(b)) => a.cmp(b),
                        (Value::Text(a), Value::Text(b)) => a.cmp(b),
                        _ => std::cmp::Ordering::Equal,
                    });
                    Value::List(xs)
                }
                _ => return Err(fail("E0406", e.span, "bad list.sort")),
            },
            ("text", "slice") => match (&vals[0], &vals[1], &vals[2]) {
                (Value::Text(t), Value::Int(start), Value::Int(end)) => {
                    let a = (*start).max(0) as usize;
                    let b = (*end).max(0) as usize;
                    Value::Text(t.chars().skip(a).take(b.saturating_sub(a)).collect())
                }
                _ => return Err(fail("E0406", e.span, "bad text.slice")),
            },
            ("text", "find") => match (&vals[0], &vals[1]) {
                (Value::Text(t), Value::Text(part)) => match t.find(part) {
                    Some(i) => Value::Variant("Some".into(), vec![Value::Int(t[..i].chars().count() as i64)]),
                    None => Value::Variant("None".into(), vec![]),
                },
                _ => return Err(fail("E0406", e.span, "bad text.find")),
            },
            ("text", "split") => match (&vals[0], &vals[1]) {
                (Value::Text(t), Value::Text(sep)) => Value::List(t.split(sep.as_str()).map(|x| Value::Text(x.into())).collect()),
                _ => return Err(fail("E0406", e.span, "bad text.split")),
            },
            ("text", "to_int") => match &vals[0] {
                Value::Text(t) => match t.parse::<i64>() {
                    Ok(i) => Value::Variant("Some".into(), vec![Value::Int(i)]),
                    Err(_) => Value::Variant("None".into(), vec![]),
                },
                _ => return Err(fail("E0406", e.span, "bad text.to_int")),
            },
            ("text", "from_int") => Value::Text(vals[0].to_string()),
            ("text", "len") => match &vals[0] {
                Value::Text(s) => Value::Int(s.chars().count() as i64),
                _ => return Err(fail("E0406", e.span, "bad text.len")),
            },
            _ => return Err(fail("E0406", e.span, format!("unknown host binding {}.{}", ns, member))),
        })
    }
}
