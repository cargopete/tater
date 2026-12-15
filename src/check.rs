//! Static checker: types (E02xx), effects (E03xx), contracts (E04xx),
//! machines (E05xx) and rules (E06xx).

use crate::ast::*;
use crate::diag::{Applicability, Diag, Edit, Fix, Span};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

pub const EFFECTS: &[&str] = &["io", "net", "time"];
pub const HOST_NS: &[&str] = &["io", "net", "time", "list", "text"];

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    Int,
    Bool,
    Text,
    Unit,
    Named(String),
    Option(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    List(Box<Ty>),
    /// Inference hole from `None`, `Ok(_)`, `Err(_)`, `[]`, or an earlier error.
    Unknown,
    /// Type of `todo()`: never returns.
    Never,
}

impl std::fmt::Display for Ty {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Ty::Int => write!(f, "Int"),
            Ty::Bool => write!(f, "Bool"),
            Ty::Text => write!(f, "Text"),
            Ty::Unit => write!(f, "Unit"),
            Ty::Named(n) => write!(f, "{}", n),
            Ty::Option(t) => write!(f, "Option<{}>", t),
            Ty::Result(a, b) => write!(f, "Result<{}, {}>", a, b),
            Ty::List(t) => write!(f, "List<{}>", t),
            Ty::Unknown => write!(f, "_"),
            Ty::Never => write!(f, "Never"),
        }
    }
}

pub fn compat(a: &Ty, b: &Ty) -> bool {
    match (a, b) {
        (Ty::Unknown, _) | (_, Ty::Unknown) | (Ty::Never, _) | (_, Ty::Never) => true,
        (Ty::Option(x), Ty::Option(y)) | (Ty::List(x), Ty::List(y)) => compat(x, y),
        (Ty::Result(a1, b1), Ty::Result(a2, b2)) => compat(a1, a2) && compat(b1, b2),
        _ => a == b,
    }
}

/// The more specific of two compatible types.
fn join(a: &Ty, b: &Ty) -> Ty {
    match (a, b) {
        (Ty::Unknown, x) | (x, Ty::Unknown) | (Ty::Never, x) | (x, Ty::Never) => x.clone(),
        (Ty::Option(x), Ty::Option(y)) => Ty::Option(Box::new(join(x, y))),
        (Ty::List(x), Ty::List(y)) => Ty::List(Box::new(join(x, y))),
        (Ty::Result(a1, b1), Ty::Result(a2, b2)) => Ty::Result(Box::new(join(a1, a2)), Box::new(join(b1, b2))),
        _ => a.clone(),
    }
}

pub fn glob_match(pat: &str, s: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = s.chars().collect();
    fn go(p: &[char], t: &[char]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some('*') => (0..=t.len()).any(|i| go(&p[1..], &t[i..])),
            Some('?') => !t.is_empty() && go(&p[1..], &t[1..]),
            Some(c) => t.first() == Some(c) && go(&p[1..], &t[1..]),
        }
    }
    go(&p, &t)
}

struct Sig {
    params: Vec<Ty>,
    ret: Ty,
}

struct CallSite {
    callee: String,
    user: bool,
    effects: Vec<String>,
    span: Span,
}

struct FnCx {
    ret: Option<Ty>,
    in_test: bool,
    in_contract: bool,
    calls: Vec<CallSite>,
}

pub struct Checker<'a> {
    src: &'a str,
    pub diags: Vec<Diag>,
    records: HashMap<String, Vec<(String, Ty)>>,
    sums: HashMap<String, Vec<(String, Vec<Ty>)>>,
    variant_of: HashMap<String, String>,
    machines: HashMap<String, &'a Machine>,
    fns: HashMap<String, &'a FnDecl>,
    sigs: HashMap<String, Sig>,
    rules: Vec<&'a Rule>,
}

pub fn check(src: &str, items: &[Item]) -> Vec<Diag> {
    let mut c = Checker {
        src,
        diags: vec![],
        records: HashMap::new(),
        sums: HashMap::new(),
        variant_of: HashMap::new(),
        machines: HashMap::new(),
        fns: HashMap::new(),
        sigs: HashMap::new(),
        rules: items.iter().filter_map(|it| if let Item::Rule(r) = it { Some(r) } else { None }).collect(),
    };
    c.run(items);
    let mut d = c.diags;
    crate::diag::sort_diags(&mut d);
    d
}

impl<'a> Checker<'a> {
    fn err(&mut self, code: &'static str, span: Span, msg: impl Into<String>) {
        self.diags.push(Diag::new(code, span, msg));
    }

    fn run(&mut self, items: &'a [Item]) {
        // 1. collect type names
        let mut type_names: BTreeMap<String, Span> = BTreeMap::new();
        for b in ["Int", "Bool", "Text", "Unit", "Option", "Result", "List"] {
            type_names.insert(b.to_string(), Span::default());
        }
        for it in items {
            let (n, s) = match it {
                Item::Type(t) => (&t.name, t.name_span),
                Item::Machine(m) => (&m.name, m.name_span),
                _ => continue,
            };
            if type_names.contains_key(n) {
                self.err("E0207", s, format!("type `{}` is defined more than once", n));
            } else {
                type_names.insert(n.clone(), s);
            }
        }
        let mut variant_spans: HashMap<String, Span> = HashMap::new();
        for b in ["Some", "None", "Ok", "Err"] {
            variant_spans.insert(b.to_string(), Span::default());
        }
        // 2. resolve type bodies
        for it in items {
            match it {
                Item::Type(t) => match &t.body {
                    TypeBody::Record(fs) => {
                        let mut v = vec![];
                        for f in fs {
                            if v.iter().any(|(n, _): &(String, Ty)| *n == f.name) {
                                self.err("E0207", f.span, format!("field `{}` is defined more than once", f.name));
                            }
                            let ty = self.resolve(&f.ty, &type_names);
                            v.push((f.name.clone(), ty));
                        }
                        self.records.entry(t.name.clone()).or_insert(v);
                    }
                    TypeBody::Sum(vs) => {
                        let mut v = vec![];
                        for var in vs {
                            if variant_spans.contains_key(&var.name) {
                                self.err("E0207", var.span, format!("variant `{}` is defined more than once", var.name));
                            }
                            variant_spans.insert(var.name.clone(), var.span);
                            self.variant_of.insert(var.name.clone(), t.name.clone());
                            let tys = var.fields.iter().map(|f| self.resolve(f, &type_names)).collect();
                            v.push((var.name.clone(), tys));
                        }
                        self.sums.insert(t.name.clone(), v);
                    }
                },
                Item::Machine(m) => {
                    let mut v = vec![];
                    for (s, sp) in &m.states {
                        if variant_spans.contains_key(s) {
                            self.err("E0207", *sp, format!("state `{}` is defined more than once", s));
                        }
                        variant_spans.insert(s.clone(), *sp);
                        self.variant_of.insert(s.clone(), m.name.clone());
                        v.push((s.clone(), vec![]));
                    }
                    self.sums.insert(m.name.clone(), v);
                    self.machines.insert(m.name.clone(), m);
                }
                _ => {}
            }
        }
        // 3. fn signatures
        for it in items {
            if let Item::Fn(f) = it {
                if self.fns.contains_key(&f.name) || ["assert", "is_err", "is_ok", "todo"].contains(&f.name.as_str()) || HOST_NS.contains(&f.name.as_str()) {
                    self.err("E0207", f.name_span, format!("function `{}` is defined more than once or shadows a built-in", f.name));
                    continue;
                }
                let params: Vec<Ty> = f.params.iter().map(|p| self.resolve(&p.ty, &type_names)).collect();
                let ret = self.resolve(&f.ret, &type_names);
                if f.tool {
                    self.check_tool(f, &params, &ret);
                }
                if let Some(u) = &f.uses {
                    for (e, s) in &u.effects {
                        if !EFFECTS.contains(&e.as_str()) {
                            self.err("E0302", *s, format!("unknown effect `{}`; the effects are `io`, `net` and `time`", e));
                        }
                    }
                }
                self.fns.insert(f.name.clone(), f);
                self.sigs.insert(f.name.clone(), Sig { params, ret });
            }
        }
        // 4. machines
        for it in items {
            if let Item::Machine(m) = it {
                self.check_machine(m);
            }
        }
        // 5. bodies + effects
        // fn -> (user callees, effects of its own host calls, declared effects)
        let mut graph: Graph = BTreeMap::new();
        let mut test_names: BTreeSet<String> = BTreeSet::new();
        for it in items {
            match it {
                Item::Fn(f) => {
                    if !self.fns.get(&f.name).is_some_and(|g| std::ptr::eq(*g, f)) {
                        continue;
                    }
                    let calls = self.check_fn(f);
                    let mut callees = vec![];
                    let mut host = BTreeSet::new();
                    for c in &calls {
                        if c.user {
                            callees.push(c.callee.clone());
                        } else {
                            host.extend(c.effects.iter().cloned());
                        }
                    }
                    let declared: BTreeSet<String> = f.declared_effects().into_iter().collect();
                    graph.insert(f.name.clone(), (callees, host, declared));
                    self.check_effects(f, &calls);
                }
                Item::Test(t) => {
                    if !test_names.insert(t.name.clone()) {
                        self.err("E0207", t.span, format!("test \"{}\" is defined more than once", t.name));
                    }
                    let mut cx = FnCx { ret: None, in_test: true, in_contract: false, calls: vec![] };
                    let mut env = vec![];
                    self.expr(&t.body, &mut env, &mut cx);
                }
                _ => {}
            }
        }
        // 6. rules
        let eff = transitive_effects(&graph);
        for it in items {
            if let Item::Rule(r) = it {
                let e = &r.effect.0;
                if !EFFECTS.contains(&e.as_str()) {
                    self.err("E0602", r.effect.1, format!("rule \"{}\" names unknown effect `{}`; the effects are `io`, `net` and `time`", r.name, e));
                    continue;
                }
                for (name, set) in &eff {
                    if !glob_match(&r.glob, name) || !set.contains(e) {
                        continue;
                    }
                    let how = effect_chain(&graph, &eff, name, e);
                    let f = self.fns[name];
                    self.diags.push(
                        Diag::new(
                            "E0601",
                            f.name_span,
                            format!("fn `{}` has effect `{}` ({}), but rule \"{}\" forbids `{}` in \"{}\"", name, e, how, r.name, e, r.glob),
                        )
                        .note(format!("rule \"{}\" is declared here", r.name), r.span),
                    );
                }
            }
        }
    }

    fn resolve(&mut self, t: &TypeExpr, names: &BTreeMap<String, Span>) -> Ty {
        let arity = |n: usize, me: &mut Self| {
            if t.args.len() != n {
                me.err("E0203", t.span, format!("type `{}` takes {} type argument(s), found {}", t.name, n, t.args.len()));
                false
            } else {
                true
            }
        };
        match t.name.as_str() {
            "Int" | "Bool" | "Text" | "Unit" => {
                if !arity(0, self) {
                    return Ty::Unknown;
                }
                match t.name.as_str() {
                    "Int" => Ty::Int,
                    "Bool" => Ty::Bool,
                    "Text" => Ty::Text,
                    _ => Ty::Unit,
                }
            }
            "Option" => {
                if !arity(1, self) {
                    return Ty::Unknown;
                }
                Ty::Option(Box::new(self.resolve(&t.args[0], names)))
            }
            "List" => {
                if !arity(1, self) {
                    return Ty::Unknown;
                }
                Ty::List(Box::new(self.resolve(&t.args[0], names)))
            }
            "Result" => {
                if !arity(2, self) {
                    return Ty::Unknown;
                }
                Ty::Result(Box::new(self.resolve(&t.args[0], names)), Box::new(self.resolve(&t.args[1], names)))
            }
            n if names.contains_key(n) => {
                if !arity(0, self) {
                    return Ty::Unknown;
                }
                Ty::Named(n.to_string())
            }
            n => {
                self.err("E0203", t.span, format!("unknown type `{}`; there is no `any`, `null` or user generics", n));
                Ty::Unknown
            }
        }
    }

    fn check_fn(&mut self, f: &'a FnDecl) -> Vec<CallSite> {
        let sig = &self.sigs[&f.name];
        let ret = sig.ret.clone();
        let mut env: Vec<(String, Ty)> = f.params.iter().zip(sig.params.iter()).map(|(p, t)| (p.name.clone(), t.clone())).collect();
        let mut seen = BTreeSet::new();
        for p in &f.params {
            if !seen.insert(&p.name) {
                self.err("E0207", p.span, format!("parameter `{}` is defined more than once", p.name));
            }
        }
        for (i, c) in f.requires.iter().chain(f.ensures.iter()).enumerate() {
            let is_ensures = i >= f.requires.len();
            let mut cenv = env.clone();
            if is_ensures {
                cenv.push(("result".into(), ret.clone()));
            }
            let mut cx = FnCx { ret: None, in_test: false, in_contract: true, calls: vec![] };
            let t = self.expr(c, &mut cenv, &mut cx);
            let kw = if is_ensures { "ensures" } else { "requires" };
            if !compat(&t, &Ty::Bool) {
                self.err("E0401", c.span, format!("`{}` clause must have type `Bool`, found `{}`", kw, t));
            }
            for call in &cx.calls {
                if let Some(e) = call.effects.first() {
                    self.err("E0402", call.span, format!("`{}` clause calls `{}`, which uses `{}`; contracts must be effect-free", kw, call.callee, e));
                }
            }
        }
        let mut cx = FnCx { ret: Some(ret.clone()), in_test: false, in_contract: false, calls: vec![] };
        let t = self.expr(&f.body, &mut env, &mut cx);
        if !compat(&t, &ret) {
            let span = tail_span(&f.body);
            self.err("E0201", span, format!("fn `{}` returns `{}`, but its body has type `{}`", f.name, ret, t));
        }
        cx.calls
    }

    fn check_effects(&mut self, f: &FnDecl, calls: &[CallSite]) {
        let declared = f.declared_effects();
        let mut reported = BTreeSet::new();
        for c in calls {
            for e in &c.effects {
                if declared.contains(e) || !reported.insert(e.clone()) {
                    continue;
                }
                let declares =
                    if declared.is_empty() { "declares no effects".to_string() } else { format!("declares only `uses {{{}}}`", declared.join(", ")) };
                let msg = format!("fn `{}` calls `{}`, which uses `{}`, but `{}` {}", f.name, c.callee, e, f.name, declares);
                let edit = match &f.uses {
                    None => Edit { span: Span::at(f.ret.span.end), insert: format!(" uses {{{}}}", e) },
                    Some(u) if u.effects.is_empty() => Edit { span: Span::at(u.span.end - 1), insert: e.clone() },
                    Some(u) => Edit { span: Span::at(u.span.end - 1), insert: format!(", {}", e) },
                };
                let mut d = Diag::new("E0301", c.span, msg);
                if c.user {
                    let callee = self.fns[&c.callee];
                    if let Some(u) = &callee.uses {
                        d = d.note(format!("`{}` declares `uses {{{}}}` here", c.callee, callee.declared_effects().join(", ")), u.span);
                    }
                }
                // Declaring an effect that a `forbid` rule bans for this fn only trades E0301 for E0601,
                // so the fix is no longer mechanical: downgrade it to `suggested` and say why.
                let blocking = self.rules.iter().find(|r| r.effect.0 == *e && glob_match(&r.glob, &f.name)).copied();
                let applicability = match blocking {
                    Some(r) => {
                        d = d.note(format!("declaring `{}` would violate rule \"{}\"; remove the call instead", e, r.name), r.span);
                        Applicability::Suggested
                    }
                    None => Applicability::Safe,
                };
                d = d.fix(Fix { title: format!("declare the effect on `{}`", f.name), applicability, edits: vec![edit] });
                self.diags.push(d);
            }
        }
    }

    fn check_tool(&mut self, f: &FnDecl, params: &[Ty], ret: &Ty) {
        if f.doc.is_empty() {
            self.err("E0701", f.name_span, format!("tool `{}` has no `///` doc; it is the description a model reads to decide when to call it", f.name));
        }
        let sites = f.params.iter().zip(params).map(|(p, t)| (format!("parameter `{}`", p.name), p.ty.span, t));
        for (what, span, ty) in sites.chain(std::iter::once(("the return type".to_string(), f.ret.span, ret))) {
            if let Some(bad) = self.nested_option(ty, &mut BTreeSet::new()) {
                self.err(
                    "E0702",
                    span,
                    format!("tool `{}` cannot cross the JSON boundary: {} contains `{}`, whose `None` and `Some` would both encode as null", f.name, what, bad),
                );
            }
        }
    }

    /// The first `Option<Option<_>>` or `Option<Unit>` reachable from `t`, through record fields and variant payloads.
    fn nested_option(&self, t: &Ty, seen: &mut BTreeSet<String>) -> Option<Ty> {
        match t {
            Ty::Option(inner) if matches!(**inner, Ty::Option(_) | Ty::Unit) => Some(t.clone()),
            Ty::Option(x) | Ty::List(x) => self.nested_option(x, seen),
            Ty::Result(a, b) => self.nested_option(a, seen).or_else(|| self.nested_option(b, seen)),
            Ty::Named(n) if seen.insert(n.clone()) => {
                let fields = self.records.get(n).into_iter().flatten().map(|(_, t)| t);
                let payloads = self.sums.get(n).into_iter().flatten().flat_map(|(_, ts)| ts);
                fields.chain(payloads).find_map(|t| self.nested_option(t, seen))
            }
            _ => None,
        }
    }

    fn check_machine(&mut self, m: &Machine) {
        let states: Vec<&str> = m.states.iter().map(|s| s.0.as_str()).collect();
        let known = |me: &mut Self, (n, s): &(String, Span)| {
            if !states.contains(&n.as_str()) {
                me.err("E0506", *s, format!("`{}` is not a state of machine `{}`", n, m.name));
                false
            } else {
                true
            }
        };
        if !known(self, &m.initial) {
            return;
        }
        // Report unknown states, then keep checking with only the well-formed lines.
        let mut m2 = m.clone();
        m2.finals.retain(|f| known(self, f));
        m2.trans.retain(|t| {
            let a = known(self, &t.from);
            known(self, &t.to) && a
        });
        m2.nevers.retain(|n| {
            let a = known(self, &n.from);
            known(self, &n.to) && a
        });
        let m = &m2;
        let finals: BTreeSet<&str> = m.finals.iter().map(|f| f.0.as_str()).collect();
        let mut seen: HashMap<(&str, &str), Span> = HashMap::new();
        for t in &m.trans {
            if finals.contains(t.from.0.as_str()) {
                self.diags.push(
                    Diag::new("E0503", t.span, format!("transition `{}` leaves `{}`, which is a final state", t.event, t.from.0))
                        .note(format!("`{}` is declared final here", t.from.0), m.finals.iter().find(|f| f.0 == t.from.0).unwrap().1),
                );
            }
            if let Some(prev) = seen.get(&(t.from.0.as_str(), t.event.as_str())) {
                self.diags.push(
                    Diag::new("E0504", t.span, format!("machine `{}` already handles event `{}` in state `{}`", m.name, t.event, t.from.0))
                        .note("first transition is here", *prev),
                );
            } else {
                seen.insert((t.from.0.as_str(), t.event.as_str()), t.span);
            }
        }
        // BFS over transitions: state -> path of (event, to, transition span) from `from`
        let reach = |from: &str| -> HashMap<String, Path> {
            let mut paths: HashMap<String, Path> = HashMap::new();
            let mut q: VecDeque<(String, Path)> = VecDeque::new();
            q.push_back((from.to_string(), vec![]));
            while let Some((cur, path)) = q.pop_front() {
                for t in m.trans.iter().filter(|t| t.from.0 == cur) {
                    if !paths.contains_key(&t.to.0) {
                        let mut p = path.clone();
                        p.push((t.event.clone(), t.to.0.clone(), t.span));
                        paths.insert(t.to.0.clone(), p.clone());
                        q.push_back((t.to.0.clone(), p));
                    }
                }
            }
            paths
        };
        let from_init = reach(&m.initial.0);
        for (s, sp) in &m.states {
            if *s != m.initial.0 && !from_init.contains_key(s) {
                self.err("E0501", *sp, format!("state `{}` of machine `{}` is unreachable from initial state `{}`", s, m.name, m.initial.0));
            }
            if !finals.contains(s.as_str()) && !m.trans.iter().any(|t| t.from.0 == *s) {
                self.err("E0502", *sp, format!("state `{}` is not final but has no outgoing transition; mark it `final` or add an `on` transition", s));
            }
        }
        for n in &m.nevers {
            if let Some(path) = reach(&n.from.0).get(&n.to.0) {
                let steps: Vec<String> = path.iter().map(|(ev, to, _)| format!("--{}--> {}", ev, to)).collect();
                self.diags.push(
                    Diag::new("E0505", n.span, format!("`never {} ~> {}` is violated by the path {} {}", n.from.0, n.to.0, n.from.0, steps.join(" ")))
                        .note("the path starts with this transition", path[0].2),
                );
            }
        }
    }

    fn lookup(env: &[(String, Ty)], n: &str) -> Option<Ty> {
        env.iter().rev().find(|(k, _)| k == n).map(|(_, t)| t.clone())
    }

    fn expect(&mut self, t: &Ty, want: &Ty, span: Span, what: &str) {
        if !compat(t, want) {
            self.err("E0201", span, format!("{} expects `{}`, found `{}`", what, want, t));
        }
    }

    fn expr(&mut self, e: &Expr, env: &mut Vec<(String, Ty)>, cx: &mut FnCx) -> Ty {
        match &e.kind {
            ExprKind::Int(_) => Ty::Int,
            ExprKind::Str(_) => Ty::Text,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Unit => Ty::Unit,
            ExprKind::Var(n) => match Self::lookup(env, n) {
                Some(t) => t,
                None => {
                    let hint = if self.fns.contains_key(n) { " (functions are not values; call it)" } else { "" };
                    self.err("E0202", e.span, format!("unknown name `{}`{}", n, hint));
                    Ty::Unknown
                }
            },
            ExprKind::Upper(n) => self.ctor_value(n, e.span),
            ExprKind::Record(n, fields) => {
                let Some(decl) = self.records.get(n).cloned() else {
                    self.err("E0203", e.span, format!("`{}` is not a record type", n));
                    return Ty::Unknown;
                };
                for (fname, fe) in fields {
                    let t = self.expr(fe, env, cx);
                    match decl.iter().find(|(k, _)| k == fname) {
                        Some((_, ft)) => self.expect(&t, ft, fe.span, &format!("field `{}.{}`", n, fname)),
                        None => self.err("E0206", fe.span, format!("record `{}` has no field `{}`", n, fname)),
                    }
                }
                for (k, _) in &decl {
                    if !fields.iter().any(|(f, _)| f == k) {
                        self.err("E0206", e.span, format!("record literal `{}` is missing field `{}`", n, k));
                    }
                }
                Ty::Named(n.clone())
            }
            ExprKind::Field(base, name) => {
                if let ExprKind::Upper(tn) = &base.kind {
                    if self.sums.contains_key(tn) {
                        return match self.sums[tn].iter().find(|(v, _)| v == name) {
                            Some((_, fs)) if fs.is_empty() => Ty::Named(tn.clone()),
                            Some(_) => {
                                self.err("E0205", e.span, format!("variant `{}.{}` takes arguments", tn, name));
                                Ty::Unknown
                            }
                            None => {
                                self.err("E0202", e.span, format!("`{}` has no variant `{}`", tn, name));
                                Ty::Unknown
                            }
                        };
                    }
                }
                let bt = self.expr(base, env, cx);
                match &bt {
                    Ty::Named(r) if self.records.contains_key(r) => match self.records[r].iter().find(|(k, _)| k == name) {
                        Some((_, t)) => t.clone(),
                        None => {
                            self.err("E0206", e.span, format!("record `{}` has no field `{}`", r, name));
                            Ty::Unknown
                        }
                    },
                    Ty::Unknown => Ty::Unknown,
                    t => {
                        self.err("E0206", e.span, format!("type `{}` has no field `{}`", t, name));
                        Ty::Unknown
                    }
                }
            }
            ExprKind::Call(callee, args) => self.call(e, callee, args, env, cx),
            ExprKind::Try(inner) => {
                let t = self.expr(inner, env, cx);
                let (ok, er) = match t {
                    Ty::Result(a, b) => (*a, *b),
                    Ty::Unknown => (Ty::Unknown, Ty::Unknown),
                    other => {
                        self.err("E0208", e.span, format!("`?` needs a `Result`, found `{}`", other));
                        return Ty::Unknown;
                    }
                };
                if cx.in_contract {
                    self.err("E0208", e.span, "`?` is not allowed in contracts");
                } else if !cx.in_test {
                    match &cx.ret {
                        Some(Ty::Result(_, re)) => {
                            if !compat(&er, re) {
                                self.err("E0208", e.span, format!("`?` propagates error type `{}`, but the function's error type is `{}`", er, re));
                            }
                        }
                        Some(r) => {
                            let r = r.clone();
                            self.err("E0208", e.span, format!("`?` can only be used in a function returning `Result`, this one returns `{}`", r))
                        }
                        None => {}
                    }
                }
                ok
            }
            ExprKind::Unary(op, inner) => {
                let t = self.expr(inner, env, cx);
                let want = if *op == UnOp::Not { Ty::Bool } else { Ty::Int };
                self.expect(&t, &want, inner.span, if *op == UnOp::Not { "`!`" } else { "unary `-`" });
                want
            }
            ExprKind::Binary(op, l, r) => {
                let lt = self.expr(l, env, cx);
                let rt = self.expr(r, env, cx);
                use BinOp::*;
                match op {
                    Add if lt == Ty::Text || rt == Ty::Text => {
                        self.expect(&lt, &Ty::Text, l.span, "`+` on Text");
                        self.expect(&rt, &Ty::Text, r.span, "`+` on Text");
                        Ty::Text
                    }
                    Add | Sub | Mul | Div => {
                        self.expect(&lt, &Ty::Int, l.span, &format!("`{}`", op.as_str()));
                        self.expect(&rt, &Ty::Int, r.span, &format!("`{}`", op.as_str()));
                        Ty::Int
                    }
                    Lt | Le | Gt | Ge => {
                        self.expect(&lt, &Ty::Int, l.span, &format!("`{}`", op.as_str()));
                        self.expect(&rt, &Ty::Int, r.span, &format!("`{}`", op.as_str()));
                        Ty::Bool
                    }
                    And | Or => {
                        self.expect(&lt, &Ty::Bool, l.span, &format!("`{}`", op.as_str()));
                        self.expect(&rt, &Ty::Bool, r.span, &format!("`{}`", op.as_str()));
                        Ty::Bool
                    }
                    Eq | Ne => {
                        if !compat(&lt, &rt) {
                            self.err("E0201", e.span, format!("cannot compare `{}` with `{}`", lt, rt));
                        }
                        Ty::Bool
                    }
                }
            }
            ExprKind::If(c, t, f) => {
                let ct = self.expr(c, env, cx);
                self.expect(&ct, &Ty::Bool, c.span, "`if` condition");
                let tt = self.expr(t, env, cx);
                let ft = self.expr(f, env, cx);
                if !compat(&tt, &ft) {
                    self.err("E0201", tail_span(f), format!("`if` branches have different types: `{}` and `{}`", tt, ft));
                }
                join(&tt, &ft)
            }
            ExprKind::Block(stmts, tail) => {
                let mark = env.len();
                for s in stmts {
                    match s {
                        Stmt::Let(n, ann, v, _) => {
                            let mut t = self.expr(v, env, cx);
                            if let Some(a) = ann {
                                let names = self.type_names();
                                let at = self.resolve(a, &names);
                                self.expect(&t, &at, v.span, &format!("`let {}: {}`", n, at));
                                t = at;
                            }
                            env.push((n.clone(), t));
                        }
                        Stmt::Expr(x) => {
                            self.expr(x, env, cx);
                        }
                    }
                }
                let t = self.expr(tail, env, cx);
                env.truncate(mark);
                t
            }
            ExprKind::List(items) => {
                let mut el = Ty::Unknown;
                for it in items {
                    let t = self.expr(it, env, cx);
                    if !compat(&t, &el) {
                        self.err("E0201", it.span, format!("list elements must share one type: expected `{}`, found `{}`", el, t));
                    }
                    el = join(&el, &t);
                }
                Ty::List(Box::new(el))
            }
            ExprKind::Match(scrut, arms) => self.match_expr(e, scrut, arms, env, cx),
        }
    }

    fn type_names(&self) -> BTreeMap<String, Span> {
        let mut m = BTreeMap::new();
        for k in self.records.keys().chain(self.sums.keys()) {
            m.insert(k.clone(), Span::default());
        }
        m
    }

    fn ctor_value(&mut self, n: &str, span: Span) -> Ty {
        match n {
            "None" => Ty::Option(Box::new(Ty::Unknown)),
            "Some" | "Ok" | "Err" => {
                self.err("E0205", span, format!("`{}` takes one argument", n));
                Ty::Unknown
            }
            _ => match self.variant_of.get(n).cloned() {
                Some(t) => {
                    let fields = &self.sums[&t].iter().find(|(v, _)| v == n).unwrap().1;
                    if !fields.is_empty() {
                        self.err("E0205", span, format!("variant `{}` takes {} argument(s)", n, fields.len()));
                    }
                    Ty::Named(t)
                }
                None => {
                    self.err("E0202", span, format!("unknown variant or type `{}`", n));
                    Ty::Unknown
                }
            },
        }
    }

    fn args(&mut self, e: &Expr, name: &str, args: &[Expr], want: &[Ty], env: &mut Vec<(String, Ty)>, cx: &mut FnCx) -> Vec<Ty> {
        let ts: Vec<Ty> = args.iter().map(|a| self.expr(a, env, cx)).collect();
        if args.len() != want.len() {
            self.err("E0205", e.span, format!("`{}` takes {} argument(s), but {} were given", name, want.len(), args.len()));
            return ts;
        }
        for (i, (t, w)) in ts.iter().zip(want).enumerate() {
            self.expect(t, w, args[i].span, &format!("argument {} of `{}`", i + 1, name));
        }
        ts
    }

    fn call(&mut self, e: &Expr, callee: &Expr, args: &[Expr], env: &mut Vec<(String, Ty)>, cx: &mut FnCx) -> Ty {
        match &callee.kind {
            ExprKind::Var(n) if Self::lookup(env, n).is_none() => match n.as_str() {
                "assert" => {
                    self.args(e, n, args, &[Ty::Bool], env, cx);
                    Ty::Unit
                }
                "is_err" | "is_ok" => {
                    let w = [Ty::Result(Box::new(Ty::Unknown), Box::new(Ty::Unknown))];
                    self.args(e, n, args, &w, env, cx);
                    Ty::Bool
                }
                "todo" => {
                    self.args(e, n, args, &[], env, cx);
                    Ty::Never
                }
                _ => {
                    let Some(sig) = self.sigs.get(n) else {
                        self.args(e, n, args, &[], env, cx);
                        self.err("E0202", callee.span, format!("unknown function `{}`", n));
                        return Ty::Unknown;
                    };
                    let (params, ret) = (sig.params.clone(), sig.ret.clone());
                    self.args(e, n, args, &params, env, cx);
                    let effects = self.fns[n].declared_effects();
                    cx.calls.push(CallSite { callee: n.clone(), user: true, effects, span: e.span });
                    ret
                }
            },
            ExprKind::Upper(n) => match n.as_str() {
                "Some" => {
                    let t = self.args(e, n, args, &[Ty::Unknown], env, cx);
                    Ty::Option(Box::new(t.into_iter().next().unwrap_or(Ty::Unknown)))
                }
                "Ok" => {
                    let t = self.args(e, n, args, &[Ty::Unknown], env, cx);
                    Ty::Result(Box::new(t.into_iter().next().unwrap_or(Ty::Unknown)), Box::new(Ty::Unknown))
                }
                "Err" => {
                    let t = self.args(e, n, args, &[Ty::Unknown], env, cx);
                    Ty::Result(Box::new(Ty::Unknown), Box::new(t.into_iter().next().unwrap_or(Ty::Unknown)))
                }
                _ => self.variant_call(e, n, args, env, cx),
            },
            ExprKind::Field(base, member) => {
                if let ExprKind::Upper(tn) = &base.kind {
                    if let Some(m) = self.machines.get(tn).copied() {
                        if member.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
                            if !m.trans.iter().any(|t| t.event == *member) {
                                self.err("E0202", callee.span, format!("machine `{}` has no event `{}`", tn, member));
                            }
                            self.args(e, &format!("{}.{}", tn, member), args, &[Ty::Named(tn.clone())], env, cx);
                            return Ty::Result(Box::new(Ty::Named(tn.clone())), Box::new(Ty::Text));
                        }
                    }
                    if self.sums.get(tn).is_some_and(|vs| vs.iter().any(|(v, _)| v == member)) {
                        return self.variant_call(e, member, args, env, cx);
                    }
                    self.err("E0202", callee.span, format!("`{}.{}` is not a machine event or variant", tn, member));
                    return Ty::Unknown;
                }
                if let ExprKind::Var(ns) = &base.kind {
                    if HOST_NS.contains(&ns.as_str()) && Self::lookup(env, ns).is_none() {
                        return self.host_call(e, ns, member, args, env, cx);
                    }
                }
                self.err("E0202", callee.span, "only functions, variants, machine events and host bindings can be called (no higher-order functions in v0.1)");
                Ty::Unknown
            }
            _ => {
                self.err("E0202", callee.span, "only functions, variants, machine events and host bindings can be called (no higher-order functions in v0.1)");
                Ty::Unknown
            }
        }
    }

    fn variant_call(&mut self, e: &Expr, n: &str, args: &[Expr], env: &mut Vec<(String, Ty)>, cx: &mut FnCx) -> Ty {
        let Some(t) = self.variant_of.get(n).cloned() else {
            self.err("E0202", e.span, format!("unknown variant `{}`", n));
            return Ty::Unknown;
        };
        let fields = self.sums[&t].iter().find(|(v, _)| v == n).unwrap().1.clone();
        self.args(e, n, args, &fields, env, cx);
        Ty::Named(t)
    }

    fn host_call(&mut self, e: &Expr, ns: &str, member: &str, args: &[Expr], env: &mut Vec<(String, Ty)>, cx: &mut FnCx) -> Ty {
        let full = format!("{}.{}", ns, member);
        let u = || Box::new(Ty::Unknown);
        let (want, ret, effect): (Vec<Ty>, Ty, Option<&str>) = match full.as_str() {
            "io.print" => (vec![Ty::Unknown], Ty::Unit, Some("io")),
            "net.post" => (vec![Ty::Text, Ty::Unknown], Ty::Result(Box::new(Ty::Unit), Box::new(Ty::Text)), Some("net")),
            "time.now" => (vec![], Ty::Int, Some("time")),
            "list.len" => (vec![Ty::List(u())], Ty::Int, None),
            "list.get" | "list.push" => {
                let ts = self.args(e, &full, args, &[Ty::List(u()), if member == "get" { Ty::Int } else { Ty::Unknown }], env, cx);
                let el = match ts.first() {
                    Some(Ty::List(t)) => (**t).clone(),
                    _ => Ty::Unknown,
                };
                if member == "get" {
                    return Ty::Option(Box::new(el));
                }
                if let Some(x) = ts.get(1) {
                    if !compat(x, &el) {
                        self.err("E0201", args[1].span, format!("`list.push` on `List<{}>` expects `{}`, found `{}`", el, el, x));
                    }
                    return Ty::List(Box::new(join(&el, x)));
                }
                return Ty::List(Box::new(el));
            }
            "text.from_int" => (vec![Ty::Int], Ty::Text, None),
            "text.len" => (vec![Ty::Text], Ty::Int, None),
            _ => {
                self.args(e, &full, args, &[], env, cx);
                self.err(
                    "E0202",
                    e.span,
                    format!("unknown host binding `{}`; available: io.print, net.post, time.now, list.len, list.get, list.push, text.from_int, text.len", full),
                );
                return Ty::Unknown;
            }
        };
        self.args(e, &full, args, &want, env, cx);
        if let Some(eff) = effect {
            cx.calls.push(CallSite { callee: full, user: false, effects: vec![eff.to_string()], span: e.span });
        }
        ret
    }

    fn match_expr(&mut self, e: &Expr, scrut: &Expr, arms: &[Arm], env: &mut Vec<(String, Ty)>, cx: &mut FnCx) -> Ty {
        let st = self.expr(scrut, env, cx);
        let variants: Option<Vec<(String, Vec<Ty>)>> = match &st {
            Ty::Named(n) => self.sums.get(n).cloned(),
            Ty::Option(t) => Some(vec![("Some".into(), vec![(**t).clone()]), ("None".into(), vec![])]),
            Ty::Result(a, b) => Some(vec![("Ok".into(), vec![(**a).clone()]), ("Err".into(), vec![(**b).clone()])]),
            _ => None,
        };
        let mut covered: BTreeSet<String> = BTreeSet::new();
        let mut wild = false;
        let mut out = Ty::Never;
        for arm in arms {
            let mark = env.len();
            match &arm.pat {
                Pattern::Wild(_) => wild = true,
                Pattern::Ctor(name, binds, ps) => match variants.as_ref().and_then(|vs| vs.iter().find(|(v, _)| v == name)) {
                    Some((_, fields)) => {
                        covered.insert(name.clone());
                        if fields.len() != binds.len() {
                            self.err("E0209", *ps, format!("pattern `{}` must bind {} value(s), found {}", name, fields.len(), binds.len()));
                        }
                        for (b, t) in binds.iter().zip(fields.iter()) {
                            if b != "_" {
                                env.push((b.clone(), t.clone()));
                            }
                        }
                    }
                    None => {
                        if st != Ty::Unknown {
                            self.err("E0209", *ps, format!("pattern `{}` does not match a value of type `{}`", name, st));
                        }
                    }
                },
            }
            let t = self.expr(&arm.body, env, cx);
            env.truncate(mark);
            if !compat(&t, &out) {
                self.err("E0201", arm.body.span, format!("match arms have different types: `{}` and `{}`", out, t));
            }
            out = join(&out, &t);
        }
        if !wild && st != Ty::Unknown {
            match &variants {
                Some(vs) => {
                    let missing: Vec<&(String, Vec<Ty>)> = vs.iter().filter(|(v, _)| !covered.contains(v)).collect();
                    if !missing.is_empty() {
                        let names: Vec<String> = missing.iter().map(|(v, _)| format!("`{}`", v)).collect();
                        let last = &arms.last().unwrap().body;
                        let indent = self.indent_of(arms.last().unwrap().pat.span().start);
                        let mut ins = String::new();
                        for (v, fs) in &missing {
                            let pat = if fs.is_empty() { v.clone() } else { format!("{}({})", v, vec!["_"; fs.len()].join(", ")) };
                            ins.push_str(&format!(",\n{}{} => todo()", indent, pat));
                        }
                        self.diags.push(Diag::new("E0204", scrut.span, format!("non-exhaustive match on `{}`: missing {}", st, names.join(", "))).fix(Fix {
                            title: "add the missing arms".into(),
                            applicability: Applicability::Suggested,
                            edits: vec![Edit { span: Span::at(last.span.end), insert: ins }],
                        }));
                    }
                }
                None => {
                    let last = &arms.last().unwrap().body;
                    let indent = self.indent_of(arms.last().unwrap().pat.span().start);
                    self.diags.push(Diag::new("E0204", scrut.span, format!("non-exhaustive match on `{}`: add a `_` arm", st)).fix(Fix {
                        title: "add a `_` arm".into(),
                        applicability: Applicability::Suggested,
                        edits: vec![Edit { span: Span::at(last.span.end), insert: format!(",\n{}_ => todo()", indent) }],
                    }));
                }
            }
        }
        let _ = e;
        out
    }

    fn indent_of(&self, byte: usize) -> String {
        let start = self.src[..byte].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line = &self.src[start..byte];
        if line.trim().is_empty() {
            line.to_string()
        } else {
            " ".to_string()
        }
    }
}

fn tail_span(e: &Expr) -> Span {
    match &e.kind {
        ExprKind::Block(_, t) => tail_span(t),
        _ => e.span,
    }
}

type Graph = BTreeMap<String, (Vec<String>, BTreeSet<String>, BTreeSet<String>)>;

/// eff(f) = declared(f) ∪ host(f) ∪ ⋃ eff(callee), to a fixpoint.
fn transitive_effects(graph: &Graph) -> BTreeMap<String, BTreeSet<String>> {
    let mut eff: BTreeMap<String, BTreeSet<String>> = graph.iter().map(|(k, (_, h, d))| (k.clone(), h.union(d).cloned().collect())).collect();
    loop {
        let mut changed = false;
        for (k, (callees, _, _)) in graph {
            let mut add = BTreeSet::new();
            for c in callees {
                if let Some(s) = eff.get(c) {
                    add.extend(s.iter().cloned());
                }
            }
            let cur = eff.get_mut(k).unwrap();
            let before = cur.len();
            cur.extend(add);
            changed |= cur.len() != before;
        }
        if !changed {
            return eff;
        }
    }
}

/// Explains where effect `e` of `f` comes from, e.g. "via `a` -> `b` -> `net.post`".
fn effect_chain(graph: &Graph, eff: &BTreeMap<String, BTreeSet<String>>, f: &str, e: &str) -> String {
    let host_fn = |e: &str| match e {
        "io" => "io.print",
        "net" => "net.post",
        _ => "time.now",
    };
    let mut chain: Vec<String> = vec![];
    let mut cur = f.to_string();
    let mut seen = BTreeSet::new();
    loop {
        seen.insert(cur.clone());
        let (callees, host, _) = &graph[&cur];
        if host.contains(e) {
            chain.push(format!("`{}`", host_fn(e)));
            break;
        }
        match callees.iter().find(|c| !seen.contains(*c) && eff.get(*c).is_some_and(|s| s.contains(e))) {
            Some(c) => {
                chain.push(format!("`{}`", c));
                cur = c.clone();
            }
            None => break,
        }
    }
    if chain.is_empty() {
        "declared in its `uses` clause".to_string()
    } else if chain.len() == 1 && chain[0] == format!("`{}`", host_fn(e)) {
        format!("directly, via {}", chain[0])
    } else {
        format!("transitively, via {}", chain.join(" -> "))
    }
}

/// A machine path: (event, target state, transition span) steps.
type Path = Vec<(String, String, Span)>;
