//! Static checker: types (E02xx), effects (E03xx), contracts (E04xx),
//! machines (E05xx) and rules (E06xx).

mod fixits;

use crate::ast::*;
use crate::diag::{Diag, Edit, Fix, Span};
use fixits::{hole, tail, Call, Place};
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::Rc;

pub const EFFECTS: &[&str] = &["io", "net", "time"];
pub const HOST_NS: &[&str] = &["io", "net", "time", "list", "text"];
const HOST: &[&str] = &["io.print", "net.post", "time.now", "list.len", "list.get", "list.push", "text.from_int", "text.len"];

/// Names that no fn can have.
fn reserved(name: &str) -> bool {
    ["assert", "is_err", "is_ok", "todo"].contains(&name) || HOST_NS.contains(&name)
}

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

struct FnCx<'a> {
    /// The fn whose body this is.
    decl: Option<&'a FnDecl>,
    /// The whole fn or test.
    item: Span,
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
    /// The type of each variant, and what the variant takes.
    variant_of: HashMap<String, (String, Vec<Ty>)>,
    machines: HashMap<String, &'a Machine>,
    fns: HashMap<String, &'a FnDecl>,
    fn_order: Vec<&'a FnDecl>,
    sigs: HashMap<String, Sig>,
    rules: Vec<&'a Rule>,
    /// The built-in effects, then the declared ones.
    effects: Vec<&'a str>,
    externs: HashSet<&'a str>,
    /// The last variant of each sum type, where another could be added.
    /// Every item, to find the declaration behind a named type.
    items: &'a [Item],
    variants: HashMap<String, Span>,
    /// Who calls each fn, for those who need to know.
    callers: OnceCell<HashMap<&'a str, Vec<&'a FnDecl>>>,
    /// Every word in the file, and the names that were found to be free.
    words: OnceCell<HashSet<&'a str>>,
    free: RefCell<HashMap<String, String>>,
    work: Cell<usize>,
}

pub fn check(src: &str, items: &[Item]) -> Vec<Diag> {
    check_counted(src, items).0
}

/// Also says how much work went into the fixes, in bytes that could have been read in that time.
pub(crate) fn check_counted(src: &str, items: &[Item]) -> (Vec<Diag>, usize) {
    let mut c = Checker {
        src,
        diags: vec![],
        records: HashMap::new(),
        sums: HashMap::new(),
        variant_of: HashMap::new(),
        machines: HashMap::new(),
        fns: HashMap::new(),
        fn_order: vec![],
        sigs: HashMap::new(),
        effects: EFFECTS.to_vec(),
        externs: HashSet::new(),
        variants: HashMap::new(),
        rules: items.iter().filter_map(|it| if let Item::Rule(r) = it { Some(r) } else { None }).collect(),
        items,
        callers: OnceCell::new(),
        words: OnceCell::new(),
        free: RefCell::default(),
        work: Cell::new(0),
    };
    c.run(items);
    let mut d = c.diags;
    crate::diag::sort_diags(&mut d);
    (d, c.work.get())
}

impl<'a> Checker<'a> {
    /// Every error comes with its fixes, best first; see `fixits`.
    fn err(&mut self, code: &'static str, span: Span, msg: impl Into<String>, fixes: Vec<Fix>) {
        self.diags.push(Diag::error(code, span, msg, fixes));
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
                self.err("E0207", s, format!("type `{}` is defined more than once", n), vec![self.rename(n, s)]);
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
                                self.err("E0207", f.span, format!("field `{}` is defined more than once", f.name), vec![self.rename(&f.name, f.span)]);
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
                                let fixes = vec![self.rename(&var.name, var.span)];
                                self.err("E0207", var.span, format!("variant `{}` is defined more than once", var.name), fixes);
                            }
                            variant_spans.insert(var.name.clone(), var.span);
                            let tys: Vec<Ty> = var.fields.iter().map(|f| self.resolve(f, &type_names)).collect();
                            self.variant_of.insert(var.name.clone(), (t.name.clone(), tys.clone()));
                            v.push((var.name.clone(), tys));
                        }
                        self.variants.entry(t.name.clone()).or_insert(vs[vs.len() - 1].span);
                        self.sums.entry(t.name.clone()).or_insert(v);
                    }
                },
                Item::Machine(m) => {
                    let mut v = vec![];
                    for (s, sp) in &m.states {
                        if variant_spans.contains_key(s) {
                            self.err("E0207", *sp, format!("state `{}` is defined more than once", s), self.duplicate_state(m, s, *sp));
                        }
                        variant_spans.insert(s.clone(), *sp);
                        self.variant_of.insert(s.clone(), (m.name.clone(), vec![]));
                        v.push((s.clone(), vec![]));
                    }
                    self.sums.entry(m.name.clone()).or_insert(v);
                    self.machines.entry(m.name.clone()).or_insert(m);
                }
                _ => {}
            }
        }
        // 3. effects, then fn signatures
        for it in items {
            if let Item::Effect(d) = it {
                if self.effects.contains(&d.name.as_str()) {
                    let msg = format!("effect `{}` is declared more than once or is built in", d.name);
                    self.err("E0207", d.name_span, msg, self.duplicate_effect(d));
                } else {
                    self.effects.push(&d.name);
                }
            }
        }
        for it in items {
            if let Item::Fn(f) | Item::Extern(f) = it {
                let external = matches!(it, Item::Extern(_));
                if self.fns.contains_key(&f.name) || reserved(&f.name) {
                    let msg = format!("function `{}` is defined more than once or shadows a built-in", f.name);
                    let fixes = if external || self.externs.contains(f.name.as_str()) { vec![self.rename(&f.name, f.name_span)] } else { self.duplicate_fn(f) };
                    self.err("E0207", f.name_span, msg, fixes);
                    continue;
                }
                let params: Vec<Ty> = f.params.iter().map(|p| self.resolve(&p.ty, &type_names)).collect();
                let ret = self.resolve(&f.ret, &type_names);
                if f.tool {
                    self.check_tool(f, &params, &ret);
                }
                if external {
                    self.externs.insert(&f.name);
                    self.check_extern(f, &params, &ret);
                }
                if let Some(u) = &f.uses {
                    for (i, (e, s)) in u.effects.iter().enumerate() {
                        if !self.effects.contains(&e.as_str()) {
                            self.err("E0302", *s, format!("unknown effect `{}`; the effects are {}", e, self.effect_names()), self.unknown_effect(u, i));
                        }
                    }
                }
                self.fns.insert(f.name.clone(), f);
                self.fn_order.push(f);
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
        let mut sites: BTreeMap<&str, Vec<CallSite>> = BTreeMap::new();
        let mut test_names: BTreeSet<String> = BTreeSet::new();
        let mut eval_names: BTreeSet<String> = BTreeSet::new();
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
                    sites.insert(&f.name, calls);
                }
                Item::Extern(f) => {
                    if !self.fns.get(&f.name).is_some_and(|g| std::ptr::eq(*g, f)) {
                        continue;
                    }
                    graph.insert(f.name.clone(), (vec![], BTreeSet::new(), f.declared_effects().into_iter().collect()));
                    sites.insert(&f.name, vec![]);
                }
                Item::Test(t) => {
                    if let Some(u) = &t.using {
                        self.check_using(u);
                    }
                    if !test_names.insert(t.name.clone()) {
                        self.err("E0207", t.span, format!("test \"{}\" is defined more than once", t.name), self.duplicate_test(t));
                    }
                    let mut cx = FnCx { decl: None, item: t.span, ret: None, in_test: true, in_contract: false, calls: vec![] };
                    let mut env = vec![];
                    self.expr(&t.body, &mut env, &mut cx);
                }
                Item::Eval(e) => {
                    if !eval_names.insert(e.name.clone()) {
                        self.bad_eval(e, e.name_span, format!("eval \"{}\" is defined more than once", e.name), vec![]);
                    }
                    self.check_eval(e);
                }
                _ => {}
            }
        }
        for f in self.fn_order.clone() {
            self.check_effects(f, &sites[f.name.as_str()], &graph);
        }
        // 6. rules
        let eff = transitive_effects(&graph);
        for it in items {
            if let Item::Rule(r) = it {
                let e = &r.effect.0;
                if !self.effects.contains(&e.as_str()) {
                    let msg = format!("rule \"{}\" names unknown effect `{}`; the effects are {}", r.name, e, self.effect_names());
                    self.err("E0602", r.effect.1, msg, self.rule_effect(r));
                    continue;
                }
                for (name, set) in &eff {
                    if !glob_match(&r.glob, name) || !set.contains(e) {
                        continue;
                    }
                    let how = effect_chain(&graph, &eff, name, e);
                    self.work.set(self.work.get() + how.len());
                    let f = self.fns[name];
                    let brings = |c: &&CallSite| c.effects.contains(e) || c.user && eff.get(&c.callee).is_some_and(|s| s.contains(e));
                    let calls: Vec<Span> = sites[name.as_str()].iter().filter(brings).map(|c| c.span).collect();
                    let msg = format!("fn `{}` has effect `{}` ({}), but rule \"{}\" forbids `{}` in \"{}\"", name, e, how, r.name, e, r.glob);
                    let d = Diag::error("E0601", f.name_span, msg, self.forbidden(f, e, &calls));
                    self.diags.push(d.note(format!("rule \"{}\" is declared here", r.name), r.span));
                }
            }
        }
    }

    fn resolve(&mut self, t: &TypeExpr, names: &BTreeMap<String, Span>) -> Ty {
        let arity = |n: usize, me: &mut Self| {
            if t.args.len() != n {
                me.err("E0203", t.span, format!("type `{}` takes {} type argument(s), found {}", t.name, n, t.args.len()), me.type_arity(t, n, names));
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
                self.err("E0203", t.span, format!("unknown type `{}`; there is no `any`, `null` or user generics", n), self.unknown_type(t, names));
                Ty::Unknown
            }
        }
    }

    fn check_fn(&mut self, f: &'a FnDecl) -> Vec<CallSite> {
        let sig = &self.sigs[&f.name];
        let ret = sig.ret.clone();
        let mut env: Env = f.params.iter().zip(sig.params.iter()).map(|(p, t)| (p.name.clone(), t.clone())).collect();
        let mut seen = BTreeSet::new();
        for p in &f.params {
            if !seen.insert(&p.name) {
                self.err("E0207", p.span, format!("parameter `{}` is defined more than once", p.name), vec![self.rename(&p.name, p.span)]);
            }
        }
        let item = Span::new(f.name_span.start, f.body.span.end);
        for (i, c) in f.requires.iter().chain(f.ensures.iter()).enumerate() {
            let is_ensures = i >= f.requires.len();
            let mut cenv = env.clone();
            if is_ensures {
                cenv.push(("result".into(), ret.clone()));
            }
            let mut cx = FnCx { decl: None, item, ret: None, in_test: false, in_contract: true, calls: vec![] };
            let t = self.expr(c, &mut cenv, &mut cx);
            let kw = if is_ensures { "ensures" } else { "requires" };
            if !compat(&t, &Ty::Bool) {
                let mut fixes = self.convert(c, &t, &Ty::Bool, &cx, false);
                // A contract with a hole in it stops the program, so it is no contract.
                fixes.pop();
                fixes.push(self.drop_clause(kw, c));
                self.err("E0401", c.span, format!("`{}` clause must have type `Bool`, found `{}`", kw, t), fixes);
            }
            for call in &cx.calls {
                if let Some(e) = call.effects.first() {
                    let msg = format!("`{}` clause calls `{}`, which uses `{}`; contracts must be effect-free", kw, call.callee, e);
                    self.err("E0402", call.span, msg, vec![self.drop_clause(kw, c)]);
                }
            }
        }
        let mut cx = FnCx { decl: Some(f), item, ret: Some(ret.clone()), in_test: false, in_contract: false, calls: vec![] };
        let t = self.expr(&f.body, &mut env, &mut cx);
        if !compat(&t, &ret) {
            let msg = format!("fn `{}` returns `{}`, but its body has type `{}`", f.name, ret, t);
            self.err("E0201", tail(&f.body).span, msg, self.wrong_return(f, &t, &ret, &cx));
        }
        cx.calls
    }

    /// The rule that forbids effect `e` in a fn called `name`.
    fn blocking(&self, name: &str, e: &str) -> Option<&'a Rule> {
        self.rules.iter().find(|r| r.effect.0 == e && glob_match(&r.glob, name)).copied()
    }

    fn check_effects(&mut self, f: &FnDecl, calls: &[CallSite], graph: &Graph) {
        let declared = f.declared_effects();
        let mut missing: Vec<(&CallSite, &str)> = vec![];
        for c in calls {
            for e in &c.effects {
                if !declared.contains(e) && !missing.iter().any(|(_, m)| m == e) {
                    missing.push((c, e));
                }
            }
        }
        if missing.is_empty() {
            return;
        }
        // One fix for all of them, or applying one would be in the way of the next.
        let allowed: Vec<&str> = missing.iter().map(|m| m.1).filter(|e| self.blocking(&f.name, e).is_none()).collect();
        let declare = self.declare_all(f, &allowed, graph);
        let mut found = vec![];
        for (c, e) in &missing {
            let declares = if declared.is_empty() { "declares no effects".to_string() } else { format!("declares only `uses {{{}}}`", declared.join(", ")) };
            let msg = format!("fn `{}` calls `{}`, which uses `{}`, but `{}` {}", f.name, c.callee, e, f.name, declares);
            // Declaring an effect that a `forbid` rule bans for this fn only trades E0301 for E0601,
            // so the fix is no longer mechanical: downgrade it to `suggested` and say why.
            let rule = self.blocking(&f.name, e);
            let fix = match rule {
                Some(_) => Fix::suggested(format!("declare the effect on `{}`", f.name), vec![self.declare(f, &[e])]),
                None => declare.clone(),
            };
            let mut d = Diag::error("E0301", c.span, msg, vec![fix]);
            if c.user {
                let callee = self.fns[&c.callee];
                if let Some(u) = &callee.uses {
                    d = d.note(format!("`{}` declares `uses {{{}}}` here", c.callee, callee.declared_effects().join(", ")), u.span);
                }
            }
            if let Some(r) = rule {
                d = d.note(format!("declaring `{}` would violate rule \"{}\"; remove the call instead", e, r.name), r.span);
            }
            found.push(d);
        }
        self.diags.extend(found);
    }

    /// "`io`, `net` and `time`", with the declared effects in it.
    fn effect_names(&self) -> String {
        let quoted: Vec<String> = self.effects.iter().map(|e| format!("`{}`", e)).collect();
        let (last, rest) = quoted.split_last().unwrap();
        format!("{} and {}", rest.join(", "), last)
    }

    fn check_extern(&mut self, f: &FnDecl, params: &[Ty], ret: &Ty) {
        if f.doc.is_empty() {
            let fixes = self.extern_doc(f);
            self.err("E0704", f.name_span, format!("extern fn `{}` has no `///` doc; it is all there is to say what the host must do", f.name), fixes);
        }
        if f.declared_effects().is_empty() {
            let fixes = self.extern_effect(f);
            self.err(
                "E0303",
                f.name_span,
                format!("extern fn `{}` declares no effects; a call that leaves the program must say so in `uses {{..}}`", f.name),
                fixes,
            );
        }
        self.check_encodable(&format!("extern fn `{}`", f.name), f, params, ret);
    }

    fn bad_eval(&mut self, e: &Eval, span: Span, msg: String, mut fixes: Vec<Fix>) {
        fixes.truncate(2);
        fixes.push(Fix::suggested(format!("remove eval \"{}\"", e.name), vec![Edit::delete(e.span)]));
        self.err("E0801", span, msg, fixes);
    }

    fn check_eval(&mut self, e: &Eval) {
        let keys = ["run", "cases", "pass"];
        for (i, en) in e.entries.iter().enumerate() {
            if !keys.contains(&en.key.as_str()) {
                let msg = format!("`eval` has no `{}`; its entries are `run`, `cases` and `pass`", en.key);
                let fixes = keys
                    .iter()
                    .filter(|k| !e.entries.iter().any(|o| o.key == **k))
                    .map(|k| Fix::suggested(format!("write `{}`", k), vec![Edit::replace(en.key_span, *k)]))
                    .collect();
                self.bad_eval(e, en.key_span, msg, fixes);
            } else if e.entries[..i].iter().any(|o| o.key == en.key) {
                let fixes = vec![Fix::suggested("remove the repeated entry", vec![Edit::delete(en.span)])];
                self.bad_eval(e, en.key_span, format!("`eval` has `{}` twice", en.key), fixes);
            }
        }
        // After the last entry, on a line of its own.
        let last = self.src[..e.span.end - 1].trim_end();
        let text = |t: &str| if last.ends_with(',') { format!("\n  {},", t) } else { format!(",\n  {}", t) };
        let add = |what: &str, t: &str| Fix::suggested(format!("add `{}`", what), vec![Edit::insert(last.len(), text(t))]);
        let shape = |me: &mut Self, key: &str, what: &str| {
            let en = e.entries.iter().find(|en| en.key == key)?;
            me.bad_eval(e, en.key_span, format!("`{}` is {}", key, what), vec![]);
            Some(())
        };
        // A function with the one parameter that `run` has to have.
        let sole: Vec<&str> = self.fn_order.iter().filter(|f| f.params.len() == 1).map(|f| f.name.as_str()).collect();
        let want = match e.run() {
            None if e.entries.iter().any(|en| en.key == "run") => {
                shape(self, "run", "the name of the function to score");
                None
            }
            None => {
                let fixes = sole.iter().take(2).map(|n| add("run", &format!("run: {}", n))).collect();
                self.bad_eval(e, e.name_span, format!("eval \"{}\" has no `run`, the function to score", e.name), fixes);
                None
            }
            Some((f, at)) => match (self.fns.get(f), self.sigs.get(f)) {
                (Some(d), Some(sig)) if d.params.len() == 1 => Some((sig.params[0].clone(), sig.ret.clone())),
                (found, _) => {
                    let msg = match found {
                        Some(d) => format!("`run: {}` takes {} parameters, and an eval gives it one: the input of a case", f, d.params.len()),
                        None => format!("`run: {}` is not a function in this file", f),
                    };
                    let fixes =
                        self.near(f, sole.iter().copied()).into_iter().map(|n| Fix::suggested(format!("write `{}`", n), vec![Edit::replace(at, n)])).collect();
                    self.bad_eval(e, at, msg, fixes);
                    None
                }
            },
        };
        match e.pass() {
            None if e.entries.iter().any(|en| en.key == "pass") => {
                shape(self, "pass", "a whole percentage from 0 to 100");
            }
            None => self.bad_eval(
                e,
                e.name_span,
                format!("eval \"{}\" has no `pass`, the percentage of cases that must pass", e.name),
                vec![add("pass", "pass: 100")],
            ),
            Some(p) if !matches!(p.kind, ExprKind::Int(0..=100)) => {
                let fixes = vec![Fix::suggested("write `100`", vec![Edit::replace(p.span, "100")])];
                self.bad_eval(e, p.span, "`pass` is a whole percentage from 0 to 100".into(), fixes);
            }
            _ => {}
        }
        match e.cases() {
            None if e.entries.iter().any(|en| en.key == "cases") => {
                shape(self, "cases", "a list of one or more `(input, expected)` pairs");
            }
            None => self.bad_eval(e, e.name_span, format!("eval \"{}\" has no `cases`", e.name), vec![]),
            Some((cs, _)) => {
                let mut cx = FnCx { decl: None, item: e.span, ret: None, in_test: true, in_contract: false, calls: vec![] };
                for c in cs {
                    let (t_in, t_out) = (self.expr(&c.input, &mut vec![], &mut cx), self.expr(&c.expected, &mut vec![], &mut cx));
                    if let Some((p, r)) = &want {
                        self.expect(&t_in, p, &c.input, "the input of a case of an eval", &cx);
                        self.expect(&t_out, r, &c.expected, "the expected value of a case of an eval", &cx);
                    }
                }
            }
        }
    }

    fn check_using(&mut self, u: &Using) {
        for (i, s) in u.swaps.iter().enumerate() {
            let ((target, at), (with, with_at)) = (&s.target, &s.with);
            let problem = if !self.externs.contains(target.as_str()) {
                Some((*at, format!("`using` replaces `{}`, which is not an `extern fn` in this file", target)))
            } else if u.swaps[..i].iter().any(|p| p.target.0 == *target) {
                Some((*at, format!("`using` replaces `{}` more than once", target)))
            } else if !self.fns.contains_key(with) {
                Some((*with_at, format!("`using` replaces `{}` with `{}`, which is not a function in this file", target, with)))
            } else if self.externs.contains(with.as_str()) {
                Some((*with_at, format!("`using` replaces `{}` with `{}`, which is itself an `extern fn`; the replacement must have a body", target, with)))
            } else {
                let (want, got) = (&self.sigs[target], &self.sigs[with]);
                let show = |s: &Sig| format!("({}) -> {}", s.params.iter().map(Ty::to_string).collect::<Vec<_>>().join(", "), s.ret);
                (want.params != got.params || want.ret != got.ret)
                    .then(|| (*with_at, format!("`{}` is `{}`, so it cannot replace `{}`, which is `{}`", with, show(got), target, show(want))))
            };
            if let Some((span, msg)) = problem {
                let fixes = self.bad_using(u, i);
                self.err("E0304", span, msg, fixes);
            }
        }
    }

    fn check_tool(&mut self, f: &FnDecl, params: &[Ty], ret: &Ty) {
        if f.doc.is_empty() {
            let kw = self.src[..f.name_span.start].rfind("tool").unwrap_or(f.name_span.start);
            let line_start = self.src[..kw].rfind('\n').map_or(0, |i| i + 1);
            let indent: String = self.src[line_start..kw].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
            let doc = format!("{}/// Describe what `{}` does and when to call it.\n", indent, f.name);
            let fixes = vec![Fix::suggested(format!("add a `///` doc above `{}`", f.name), vec![Edit::insert(line_start, doc)])];
            self.err("E0701", f.name_span, format!("tool `{}` has no `///` doc; it is the description a model reads to decide when to call it", f.name), fixes);
        }
        self.check_encodable(&format!("tool `{}`", f.name), f, params, ret);
    }

    fn check_encodable(&mut self, whose: &str, f: &FnDecl, params: &[Ty], ret: &Ty) {
        let sites = f.params.iter().zip(params).map(|(p, t)| (format!("parameter `{}`", p.name), p.ty.span, t, &p.ty));
        for (what, span, ty, expr) in sites.chain(std::iter::once(("the return type".to_string(), f.ret.span, ret, &f.ret))) {
            if let Some(bad) = self.nested_option(ty, &mut BTreeSet::new()) {
                let fixes = self.encodable_fix(expr, &mut BTreeSet::new()).into_iter().collect();
                self.err(
                    "E0702",
                    span,
                    format!("{} cannot cross the JSON boundary: {} contains `{}`, whose `None` and `Some` would both encode as null", whose, what, bad),
                    fixes,
                );
            }
        }
    }

    /// A `suggested` rewrite of the first `Option<Option<_>>` or `Option<Unit>` reachable from `t`, searched the way
    /// `nested_option` searches: `Option<Option<T>>` becomes `Option<T>`, and `Option<Unit>` becomes `Option<Bool>`.
    fn encodable_fix(&self, t: &TypeExpr, seen: &mut BTreeSet<String>) -> Option<Fix> {
        let slice = |s: Span| self.src[s.start..s.end].to_string();
        if t.name == "Option" && t.args.len() == 1 {
            let inner = &t.args[0];
            if inner.name == "Option" && inner.args.len() == 1 {
                let edit = Edit::replace(t.span, format!("Option<{}>", slice(inner.args[0].span)));
                return Some(Fix::suggested(format!("replace `{}` with `Option<{}>`", slice(t.span), slice(inner.args[0].span)), vec![edit]));
            }
            if inner.name == "Unit" {
                return Some(Fix::suggested("replace `Option<Unit>` with `Option<Bool>`", vec![Edit::replace(t.span, "Option<Bool>")]));
            }
        }
        for a in &t.args {
            if let Some(fix) = self.encodable_fix(a, seen) {
                return Some(fix);
            }
        }
        if seen.insert(t.name.clone()) {
            let decl = self.items.iter().find_map(|it| match it {
                Item::Type(d) if d.name == t.name => Some(d),
                _ => None,
            });
            if let Some(d) = decl {
                let inner: Vec<&TypeExpr> = match &d.body {
                    TypeBody::Record(fs) => fs.iter().map(|f| &f.ty).collect(),
                    TypeBody::Sum(vs) => vs.iter().flat_map(|v| v.fields.iter()).collect(),
                };
                for e in inner {
                    if let Some(fix) = self.encodable_fix(e, seen) {
                        return Some(fix);
                    }
                }
            }
        }
        None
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
        let places = Place::all(m);
        // `line` is what to remove if the name cannot be saved.
        let known = |me: &mut Self, (n, s): &(String, Span), line: Option<Span>| {
            if !places.get(n.as_str()).is_some_and(|p| p.listed.is_some()) {
                me.err("E0506", *s, format!("`{}` is not a state of machine `{}`", n, m.name), me.unknown_state(m, &places, n, *s, line));
                false
            } else {
                true
            }
        };
        if !known(self, &m.initial, None) {
            return;
        }
        // Report unknown states, then keep checking with only the well-formed lines.
        let mut m2 = m.clone();
        m2.finals.retain(|f| known(self, f, None));
        m2.trans.retain(|t| {
            let a = known(self, &t.from, Some(t.span));
            known(self, &t.to, Some(t.span)) && a
        });
        m2.nevers.retain(|n| {
            let a = known(self, &n.from, Some(n.span));
            known(self, &n.to, Some(n.span)) && a
        });
        let (whole, m) = (m, &m2);
        let finals: BTreeSet<&str> = m.finals.iter().map(|f| f.0.as_str()).collect();
        let mut seen: HashMap<(&str, &str), Span> = HashMap::new();
        for t in &m.trans {
            if finals.contains(t.from.0.as_str()) {
                let msg = format!("transition `{}` leaves `{}`, which is a final state", t.event, t.from.0);
                let at = whole.finals[places[t.from.0.as_str()].last.unwrap()].1;
                let d = Diag::error("E0503", t.span, msg, self.leaves_final(whole, &places, t));
                self.diags.push(d.note(format!("`{}` is declared final here", t.from.0), at));
            }
            if let Some(prev) = seen.get(&(t.from.0.as_str(), t.event.as_str())) {
                let msg = format!("machine `{}` already handles event `{}` in state `{}`", m.name, t.event, t.from.0);
                self.diags.push(Diag::error("E0504", t.span, msg, self.handled_twice(&places, t)).note("first transition is here", *prev));
            } else {
                seen.insert((t.from.0.as_str(), t.event.as_str()), t.span);
            }
        }
        let reach = Reach::new(m);
        let from_init = reach.from(&m.initial.0);
        let lost = |x: &str| x != m.initial.0 && !from_init.contains_key(x);
        let names = || m.states.iter().map(|s| s.0.as_str());
        let roots = reach.roots(names().filter(|s| lost(s)));
        let open: Vec<(usize, &str)> = names().enumerate().filter(|(_, x)| !finals.contains(x) && !lost(x)).collect();
        let mut ways_in: HashMap<&str, Option<&str>> = HashMap::new();
        let mut work = 8 * (m.states.len() + m.trans.len() + m.nevers.len());
        for (s, sp) in &m.states {
            if lost(s) {
                let root = roots.get(s.as_str()).copied().unwrap_or(s);
                let from = *ways_in.entry(root).or_insert_with(|| {
                    let barred: Vec<&Never> = m.nevers.iter().filter(|n| reach.gets(root, &n.to.0)).collect();
                    // States are listed in the order things happen, so the one before is the likeliest to lead here.
                    let (before, after) = open.split_at(open.partition_point(|(i, _)| *i < places[root].listed.unwrap()));
                    let mut order = before.iter().rev().chain(after).map(|(_, x)| *x);
                    order.find(|x| {
                        work += 1 + barred.len();
                        !barred.iter().any(|n| reach.gets(&n.from.0, x))
                    })
                });
                let msg = format!("state `{}` of machine `{}` is unreachable from initial state `{}`", s, m.name, m.initial.0);
                self.err("E0501", *sp, msg, self.unreachable(whole, &places, s, root, from));
                work += 128;
            }
            if !finals.contains(s.as_str()) && !reach.out.contains_key(s.as_str()) {
                let msg = format!("state `{}` is not final but has no outgoing transition; mark it `final` or add an `on` transition", s);
                let mut fixes = self.stuck(whole, &places, s);
                if lost(s) {
                    fixes.extend(self.unreachable(whole, &places, s, s, None));
                }
                self.err("E0502", *sp, msg, fixes);
                work += 128;
            }
        }
        for n in &m.nevers {
            if let Some(path) = reach.path(&n.from.0, &n.to.0) {
                let steps: Vec<String> = path.iter().map(|t| format!("--{}--> {}", t.event, t.to.0)).collect();
                let msg = format!("`never {} ~> {}` is violated by the path {} {}", n.from.0, n.to.0, n.from.0, steps.join(" "));
                let d = Diag::error("E0505", n.span, msg, self.never_broken(whole, &places, &path));
                work += 8 * path.len();
                self.diags.push(d.note("the path starts with this transition", path[0].span));
            }
        }
        self.work.set(self.work.get() + work + 8 * reach.work());
    }

    fn lookup(env: &[(String, Ty)], n: &str) -> Option<Ty> {
        env.iter().rev().find(|(k, _)| k == n).map(|(_, t)| t.clone())
    }

    fn expect(&mut self, t: &Ty, want: &Ty, e: &Expr, what: &str, cx: &FnCx) {
        if !compat(t, want) {
            self.err("E0201", e.span, format!("{} expects `{}`, found `{}`", what, want, t), self.convert(e, t, want, cx, false));
        }
    }
    /// The same for an operand of `op`.
    fn expect_op(&mut self, t: &Ty, want: &Ty, e: &Expr, op: &str, cx: &FnCx) {
        if !compat(t, want) {
            self.err("E0201", e.span, format!("{} expects `{}`, found `{}`", op, want, t), self.convert(e, t, want, cx, true));
        }
    }

    fn expr(&mut self, e: &Expr, env: &mut Env, cx: &mut FnCx) -> Ty {
        match &e.kind {
            ExprKind::Int(_) => Ty::Int,
            ExprKind::Str(_) => Ty::Text,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Unit => Ty::Unit,
            ExprKind::Var(n) => match Self::lookup(env, n) {
                Some(t) => t,
                None => {
                    let hint = if self.fns.contains_key(n) { " (functions are not values; call it)" } else { "" };
                    self.err("E0202", e.span, format!("unknown name `{}`{}", n, hint), self.unknown_name(n, e.span, env));
                    Ty::Unknown
                }
            },
            ExprKind::Upper(n) => self.ctor_value(n, e.span),
            ExprKind::Record(n, fields) => {
                let Some(decl) = self.records.get(n).cloned() else {
                    let ts: Vec<Ty> = fields.iter().map(|(_, fe)| self.expr(fe, env, cx)).collect();
                    self.err("E0203", e.span, format!("`{}` is not a record type", n), self.not_a_record(e, n, fields, &ts));
                    return Ty::Unknown;
                };
                // A misspelt field is also a missing one, and one fix is right for both.
                let mut renames = vec![];
                for (i, (fname, fe)) in fields.iter().enumerate() {
                    let t = self.expr(fe, env, cx);
                    let at = self.field_name(fname, fe);
                    if fields[..i].iter().any(|(f, _)| f == fname) {
                        let fixes = self.drop_field(fields, i).into_iter().collect();
                        self.err("E0206", at, format!("record literal `{}` gives field `{}` more than once", n, fname), fixes);
                        continue;
                    }
                    match decl.iter().find(|(k, _)| k == fname) {
                        Some((_, ft)) => self.expect(&t, ft, fe, &format!("field `{}.{}`", n, fname), cx),
                        None => {
                            let fixes = self.unknown_field(n, fields, i);
                            renames.push(fixes[0].clone());
                            self.err("E0206", at, format!("record `{}` has no field `{}`", n, fname), fixes);
                        }
                    }
                }
                let missing: Vec<&String> = decl.iter().map(|(k, _)| k).filter(|k| !fields.iter().any(|(f, _)| f == *k)).collect();
                let mut work = decl.len() * fields.len() / 4;
                if !missing.is_empty() {
                    renames.extend(self.missing_fields(n, fields, env));
                    work += missing.len() * renames.iter().flat_map(|f| &f.edits).map(|e| 8 + e.insert.len() / 8).sum::<usize>();
                }
                for k in missing {
                    self.err("E0206", e.span, format!("record literal `{}` is missing field `{}`", n, k), renames.clone());
                }
                self.work.set(self.work.get() + work);
                Ty::Named(n.clone())
            }
            ExprKind::Field(base, name) => {
                if let ExprKind::Upper(tn) = &base.kind {
                    if self.sums.contains_key(tn) {
                        return match self.sums[tn].iter().find(|(v, _)| v == name) {
                            Some((_, fs)) if fs.is_empty() => Ty::Named(tn.clone()),
                            Some((_, fs)) => {
                                let fixes = self.missing_args(e.span, fs.len());
                                self.err("E0205", e.span, format!("variant `{}.{}` takes arguments", tn, name), fixes);
                                Ty::Unknown
                            }
                            None => {
                                self.err("E0202", e.span, format!("`{}` has no variant `{}`", tn, name), self.unknown_variant(tn, name, e.span));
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
                            let at = Span::new(e.span.end - name.len(), e.span.end);
                            self.err("E0206", at, format!("record `{}` has no field `{}`", r, name), self.no_field(e, base, &bt, name, cx));
                            Ty::Unknown
                        }
                    },
                    Ty::Unknown | Ty::Never => Ty::Unknown,
                    t => {
                        let at = Span::new(e.span.end - name.len(), e.span.end);
                        self.err("E0206", at, format!("type `{}` has no field `{}`", t, name), self.no_field(e, base, t, name, cx));
                        Ty::Unknown
                    }
                }
            }
            ExprKind::Call(callee, args) => self.call(e, callee, args, env, cx),
            ExprKind::Try(inner) => {
                let t = self.expr(inner, env, cx);
                let (ok, er) = match t {
                    Ty::Result(a, b) => (*a, *b),
                    Ty::Unknown | Ty::Never => (Ty::Unknown, Ty::Unknown),
                    other => {
                        let mut fixes = self.bad_try(e, inner, None, None, None);
                        if matches!(other, Ty::Option(_)) {
                            fixes.insert(0, self.option_try(e, inner));
                        }
                        self.err("E0208", e.span, format!("`?` needs a `Result`, found `{}`", other), fixes);
                        return Ty::Unknown;
                    }
                };
                if cx.in_contract {
                    self.err("E0208", e.span, "`?` is not allowed in contracts", self.bad_try(e, inner, Some(&ok), None, None));
                } else if !cx.in_test {
                    match &cx.ret {
                        Some(Ty::Result(_, re)) => {
                            if !compat(&er, re) {
                                let msg = format!("`?` propagates error type `{}`, but the function's error type is `{}`", er, re);
                                self.err("E0208", e.span, msg, self.bad_try(e, inner, Some(&ok), None, None));
                            }
                        }
                        Some(r) => {
                            let r = r.clone();
                            let msg = format!("`?` can only be used in a function returning `Result`, this one returns `{}`", r);
                            self.err("E0208", e.span, msg, self.bad_try(e, inner, Some(&ok), cx.decl, Some(&r)))
                        }
                        None => {}
                    }
                }
                ok
            }
            ExprKind::Unary(op, inner) => {
                let t = self.expr(inner, env, cx);
                let want = if *op == UnOp::Not { Ty::Bool } else { Ty::Int };
                self.expect_op(&t, &want, inner, if *op == UnOp::Not { "`!`" } else { "unary `-`" }, cx);
                want
            }
            ExprKind::Binary(op, l, r) => {
                let lt = self.expr(l, env, cx);
                let rt = self.expr(r, env, cx);
                use BinOp::*;
                match op {
                    Add if lt == Ty::Text || rt == Ty::Text => {
                        self.expect_op(&lt, &Ty::Text, l, "`+` on Text", cx);
                        self.expect_op(&rt, &Ty::Text, r, "`+` on Text", cx);
                        Ty::Text
                    }
                    Add | Sub | Mul | Div => {
                        self.expect_op(&lt, &Ty::Int, l, &format!("`{}`", op.as_str()), cx);
                        self.expect_op(&rt, &Ty::Int, r, &format!("`{}`", op.as_str()), cx);
                        Ty::Int
                    }
                    Lt | Le | Gt | Ge => {
                        self.expect_op(&lt, &Ty::Int, l, &format!("`{}`", op.as_str()), cx);
                        self.expect_op(&rt, &Ty::Int, r, &format!("`{}`", op.as_str()), cx);
                        Ty::Bool
                    }
                    And | Or => {
                        self.expect_op(&lt, &Ty::Bool, l, &format!("`{}`", op.as_str()), cx);
                        self.expect_op(&rt, &Ty::Bool, r, &format!("`{}`", op.as_str()), cx);
                        Ty::Bool
                    }
                    Eq | Ne => {
                        if !compat(&lt, &rt) {
                            let mut fixes = self.convert(r, &rt, &lt, cx, true);
                            fixes.pop();
                            fixes.extend(self.convert(l, &lt, &rt, cx, true));
                            self.err("E0201", e.span, format!("cannot compare `{}` with `{}`", lt, rt), fixes);
                        }
                        Ty::Bool
                    }
                }
            }
            ExprKind::If(c, t, f) => {
                let ct = self.expr(c, env, cx);
                self.expect(&ct, &Ty::Bool, c, "`if` condition", cx);
                let tt = self.expr(t, env, cx);
                let ft = self.expr(f, env, cx);
                if !compat(&tt, &ft) {
                    let mut fixes = self.convert_tail(f, &ft, &tt, cx);
                    let hole = fixes.pop();
                    fixes.extend(self.convert_tail(t, &tt, &ft, cx).into_iter().rev().skip(1).rev());
                    fixes.extend(hole);
                    self.err("E0201", tail(f).span, format!("`if` branches have different types: `{}` and `{}`", tt, ft), fixes);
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
                                if !compat(&t, &at) {
                                    let mut fixes = self.convert(v, &t, &at, cx, false);
                                    fixes.insert(fixes.len() - 1, self.wrong_annotation(a, &t));
                                    self.err("E0201", v.span, format!("`let {}: {}` expects `{}`, found `{}`", n, at, at, t), fixes);
                                }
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
                        let msg = format!("list elements must share one type: expected `{}`, found `{}`", el, t);
                        self.err("E0201", it.span, msg, self.convert(it, &t, &el, cx, false));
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
                self.err("E0205", span, format!("`{}` takes one argument", n), self.missing_args(span, 1));
                Ty::Unknown
            }
            _ => match self.variant_of.get(n).cloned() {
                Some((t, fields)) => {
                    if !fields.is_empty() {
                        self.err("E0205", span, format!("variant `{}` takes {} argument(s)", n, fields.len()), self.missing_args(span, fields.len()));
                    }
                    Ty::Named(t)
                }
                None => {
                    self.err("E0202", span, format!("unknown variant or type `{}`", n), self.unknown_upper(n, span));
                    Ty::Unknown
                }
            },
        }
    }

    /// Types the arguments of a call to `name`, whose `(` follows `callee`. `params`: their names, if it has any.
    #[allow(clippy::too_many_arguments)]
    fn args(&mut self, e: &Expr, callee: &Expr, name: &str, args: &[Expr], want: &[Ty], params: &[String], env: &mut Env, cx: &mut FnCx) -> Vec<Ty> {
        let ts: Vec<Ty> = args.iter().map(|a| self.expr(a, env, cx)).collect();
        if args.len() != want.len() {
            let fixes = self.arity(Call { e, callee: callee.span, args, ts: &ts }, want, params, env);
            self.err("E0205", e.span, format!("`{}` takes {} argument(s), but {} were given", name, want.len(), args.len()), fixes);
            return ts;
        }
        for (i, (t, w)) in ts.iter().zip(want).enumerate() {
            self.expect(t, w, &args[i], &format!("argument {} of `{}`", i + 1, name), cx);
        }
        ts
    }

    fn call(&mut self, e: &Expr, callee: &Expr, args: &[Expr], env: &mut Env, cx: &mut FnCx) -> Ty {
        const NOT_CALLABLE: &str = "only functions, variants, machine events and host bindings can be called (no higher-order functions in v0.1)";
        match &callee.kind {
            ExprKind::Var(n) if Self::lookup(env, n).is_none() => match n.as_str() {
                "assert" => {
                    self.args(e, callee, n, args, &[Ty::Bool], &[], env, cx);
                    Ty::Unit
                }
                "is_err" | "is_ok" => {
                    let w = [Ty::Result(Box::new(Ty::Unknown), Box::new(Ty::Unknown))];
                    self.args(e, callee, n, args, &w, &[], env, cx);
                    Ty::Bool
                }
                "todo" => {
                    self.args(e, callee, n, args, &[], &[], env, cx);
                    Ty::Never
                }
                _ => {
                    let Some(sig) = self.sigs.get(n) else {
                        let ts: Vec<Ty> = args.iter().map(|a| self.expr(a, env, cx)).collect();
                        self.err(
                            "E0202",
                            callee.span,
                            format!("unknown function `{}`", n),
                            self.unknown_call(n, Call { e, callee: callee.span, args, ts: &ts }, cx),
                        );
                        return Ty::Unknown;
                    };
                    let (params, ret) = (sig.params.clone(), sig.ret.clone());
                    let names: Vec<String> = self.fns[n].params.iter().map(|p| p.name.clone()).collect();
                    self.args(e, callee, n, args, &params, &names, env, cx);
                    let effects = self.fns[n].declared_effects();
                    cx.calls.push(CallSite { callee: n.clone(), user: true, effects, span: e.span });
                    ret
                }
            },
            ExprKind::Upper(n) => match n.as_str() {
                "Some" => {
                    let t = self.args(e, callee, n, args, &[Ty::Unknown], &[], env, cx);
                    Ty::Option(Box::new(t.into_iter().next().unwrap_or(Ty::Unknown)))
                }
                "Ok" => {
                    let t = self.args(e, callee, n, args, &[Ty::Unknown], &[], env, cx);
                    Ty::Result(Box::new(t.into_iter().next().unwrap_or(Ty::Unknown)), Box::new(Ty::Unknown))
                }
                "Err" => {
                    let t = self.args(e, callee, n, args, &[Ty::Unknown], &[], env, cx);
                    Ty::Result(Box::new(Ty::Unknown), Box::new(t.into_iter().next().unwrap_or(Ty::Unknown)))
                }
                _ => self.variant_call(e, callee, n, args, env, cx),
            },
            ExprKind::Field(base, member) => {
                if let ExprKind::Upper(tn) = &base.kind {
                    if let Some(m) = self.machines.get(tn).copied() {
                        if member.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
                            if !m.trans.iter().any(|t| t.event == *member) {
                                args.iter().for_each(|a| drop(self.expr(a, env, cx)));
                                let fixes = self.unknown_event(m, member, callee.span, e, args);
                                self.err("E0202", callee.span, format!("machine `{}` has no event `{}`", tn, member), fixes);
                                return Ty::Unknown;
                            }
                            self.args(e, callee, &format!("{}.{}", tn, member), args, &[Ty::Named(tn.clone())], &[], env, cx);
                            return Ty::Result(Box::new(Ty::Named(tn.clone())), Box::new(Ty::Text));
                        }
                    }
                    if self.sums.get(tn).is_some_and(|vs| vs.iter().any(|(v, _)| v == member)) {
                        return self.variant_call(e, callee, member, args, env, cx);
                    }
                    let ts: Vec<Ty> = args.iter().map(|a| self.expr(a, env, cx)).collect();
                    let fixes = self.unknown_member(tn, member, Call { e, callee: callee.span, args, ts: &ts }, cx);
                    self.err("E0202", callee.span, format!("`{}.{}` is not a machine event or variant", tn, member), fixes);
                    return Ty::Unknown;
                }
                if let ExprKind::Var(ns) = &base.kind {
                    let hidden = Self::lookup(env, ns).is_some();
                    if hidden && HOST.contains(&format!("{}.{}", ns, member).as_str()) {
                        let msg = format!("`{}` is a variable here, which hides `{}.{}`", ns, ns, member);
                        self.err("E0202", callee.span, msg, vec![self.unhide(ns, cx.item)]);
                    }
                    if HOST_NS.contains(&ns.as_str()) && !hidden || HOST.contains(&format!("{}.{}", ns, member).as_str()) {
                        return self.host_call(e, callee, ns, member, args, env, cx);
                    }
                }
                // `console.log(x)`: a namespace from elsewhere, not a value.
                let foreign = matches!(&base.kind, ExprKind::Var(ns) if Self::lookup(env, ns).is_none() && !self.fns.contains_key(ns));
                let bt = if foreign { Ty::Unknown } else { self.expr(base, env, cx) };
                let ts: Vec<Ty> = args.iter().map(|a| self.expr(a, env, cx)).collect();
                let call = Call { e, callee: callee.span, args, ts: &ts };
                let fixes = if foreign { self.unknown_call(member, call, cx) } else { self.method(base, &bt, member, call, cx) };
                self.err("E0202", callee.span, NOT_CALLABLE, fixes);
                Ty::Unknown
            }
            _ => {
                self.err("E0202", callee.span, NOT_CALLABLE, vec![hole(e.span)]);
                Ty::Unknown
            }
        }
    }

    fn variant_call(&mut self, e: &Expr, callee: &Expr, n: &str, args: &[Expr], env: &mut Env, cx: &mut FnCx) -> Ty {
        let Some((t, fields)) = self.variant_of.get(n).cloned() else {
            let ts: Vec<Ty> = args.iter().map(|a| self.expr(a, env, cx)).collect();
            let fixes = self.unknown_constructor(n, Call { e, callee: callee.span, args, ts: &ts });
            self.err("E0202", callee.span, format!("unknown variant `{}`", n), fixes);
            return Ty::Unknown;
        };
        self.args(e, callee, n, args, &fields, &[], env, cx);
        Ty::Named(t)
    }

    #[allow(clippy::too_many_arguments)]
    fn host_call(&mut self, e: &Expr, callee: &Expr, ns: &str, member: &str, args: &[Expr], env: &mut Env, cx: &mut FnCx) -> Ty {
        let full = format!("{}.{}", ns, member);
        let u = || Box::new(Ty::Unknown);
        let (want, ret, effect): (Vec<Ty>, Ty, Option<&str>) = match full.as_str() {
            "io.print" => (vec![Ty::Unknown], Ty::Unit, Some("io")),
            "net.post" => (vec![Ty::Text, Ty::Unknown], Ty::Result(Box::new(Ty::Unit), Box::new(Ty::Text)), Some("net")),
            "time.now" => (vec![], Ty::Int, Some("time")),
            "list.len" => (vec![Ty::List(u())], Ty::Int, None),
            "list.get" | "list.push" => {
                let want = [Ty::List(u()), if member == "get" { Ty::Int } else { Ty::Unknown }];
                let ts = self.args(e, callee, &full, args, &want, &[], env, cx);
                let el = match ts.first() {
                    Some(Ty::List(t)) => (**t).clone(),
                    _ => Ty::Unknown,
                };
                if member == "get" {
                    return Ty::Option(Box::new(el));
                }
                if let Some(x) = ts.get(1) {
                    if !compat(x, &el) {
                        let msg = format!("`list.push` on `List<{}>` expects `{}`, found `{}`", el, el, x);
                        self.err("E0201", args[1].span, msg, self.convert(&args[1], x, &el, cx, false));
                    }
                    return Ty::List(Box::new(join(&el, x)));
                }
                return Ty::List(Box::new(el));
            }
            "text.from_int" => (vec![Ty::Int], Ty::Text, None),
            "text.len" => (vec![Ty::Text], Ty::Int, None),
            _ => {
                let ts: Vec<Ty> = args.iter().map(|a| self.expr(a, env, cx)).collect();
                let msg = format!("unknown host binding `{}`; available: {}", full, HOST.join(", "));
                self.err("E0202", callee.span, msg, self.unknown_host(ns, member, Call { e, callee: callee.span, args, ts: &ts }));
                return Ty::Unknown;
            }
        };
        self.args(e, callee, &full, args, &want, &[], env, cx);
        if let Some(eff) = effect {
            cx.calls.push(CallSite { callee: full, user: false, effects: vec![eff.to_string()], span: e.span });
        }
        ret
    }

    fn match_expr(&mut self, e: &Expr, scrut: &Expr, arms: &[Arm], env: &mut Env, cx: &mut FnCx) -> Ty {
        let st = match self.expr(scrut, env, cx) {
            // A hole has the type that the arms want.
            Ty::Never => Ty::Unknown,
            t => t,
        };
        let variants: Option<Vec<(String, Vec<Ty>)>> = match &st {
            Ty::Named(n) => self.sums.get(n).cloned(),
            Ty::Option(t) => Some(vec![("Some".into(), vec![(**t).clone()]), ("None".into(), vec![])]),
            Ty::Result(a, b) => Some(vec![("Ok".into(), vec![(**a).clone()]), ("Err".into(), vec![(**b).clone()])]),
            _ => None,
        };
        let mut covered: BTreeSet<String> = BTreeSet::new();
        // A misspelt variant is also a missing one, and one fix is right for both.
        let mut renames = vec![];
        let mut wild = false;
        let mut out = Ty::Never;
        for (i, arm) in arms.iter().enumerate() {
            let mark = env.len();
            match &arm.pat {
                Pattern::Wild(_) => wild = true,
                Pattern::Ctor(name, binds, ps) => match variants.as_ref().and_then(|vs| vs.iter().find(|(v, _)| v == name)) {
                    Some((_, fields)) => {
                        covered.insert(name.clone());
                        if fields.len() != binds.len() {
                            let msg = format!("pattern `{}` must bind {} value(s), found {}", name, fields.len(), binds.len());
                            self.err("E0209", *ps, msg, self.pattern_arity(name, binds, fields.len(), *ps));
                        }
                        for (b, t) in binds.iter().zip(fields.iter()) {
                            if b != "_" {
                                env.push((b.clone(), t.clone()));
                            }
                        }
                    }
                    None => {
                        if st != Ty::Unknown {
                            let fixes = self.wrong_pattern(name, *ps, variants.as_deref().unwrap_or(&[]), arms, i);
                            renames.push(fixes[0].clone());
                            self.err("E0209", *ps, format!("pattern `{}` does not match a value of type `{}`", name, st), fixes);
                        }
                        // The names are there all the same, and their uses are not to blame.
                        env.extend(binds.iter().filter(|b| *b != "_").map(|b| (b.clone(), Ty::Unknown)));
                    }
                },
            }
            let t = self.expr(&arm.body, env, cx);
            env.truncate(mark);
            if !compat(&t, &out) {
                let fixes = self.convert_tail(&arm.body, &t, &out, cx);
                self.err("E0201", tail(&arm.body).span, format!("match arms have different types: `{}` and `{}`", out, t), fixes);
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
                        let gap = self.gap_before(arms.last().unwrap().pat.span().start);
                        let mut ins = String::new();
                        for (v, fs) in &missing {
                            let pat = if fs.is_empty() { v.clone() } else { format!("{}({})", v, vec!["_"; fs.len()].join(", ")) };
                            ins.push_str(&format!(",{}{} => todo()", gap, pat));
                        }
                        renames.push(Fix::suggested("add the missing arms", vec![Edit::insert(last.span.end, ins)]));
                        self.err("E0204", scrut.span, format!("non-exhaustive match on `{}`: missing {}", st, names.join(", ")), renames);
                    }
                }
                None => {
                    let last = &arms.last().unwrap().body;
                    let gap = self.gap_before(arms.last().unwrap().pat.span().start);
                    let fix = Fix::suggested("add a `_` arm", vec![Edit::insert(last.span.end, format!(",{}_ => todo()", gap))]);
                    self.err("E0204", scrut.span, format!("non-exhaustive match on `{}`: add a `_` arm", st), vec![fix]);
                }
            }
        }
        let _ = e;
        out
    }

    /// What separates the thing at `byte` from the one before: a new line and its indent, or a space.
    fn gap_before(&self, byte: usize) -> String {
        let start = self.src[..byte].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line = &self.src[start..byte];
        if line.trim().is_empty() {
            format!("\n{}", line)
        } else {
            " ".to_string()
        }
    }
}

/// Names in scope, innermost last.
type Env = Vec<(String, Ty)>;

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
/// Which states of a machine lead to which, worked out when asked.
struct Reach<'m> {
    /// The transitions out of each state.
    out: HashMap<&'m str, Vec<&'m Trans>>,
    known: RefCell<HashMap<&'m str, Firsts<'m>>>,
}
/// The states that can be got to from somewhere, each with the transition that gets there first.
type Firsts<'m> = Rc<HashMap<&'m str, &'m Trans>>;

impl<'m> Reach<'m> {
    fn new(m: &'m Machine) -> Reach<'m> {
        let mut out: HashMap<&str, Vec<&Trans>> = HashMap::new();
        m.trans.iter().for_each(|t| out.entry(&t.from.0).or_default().push(t));
        Reach { out, known: RefCell::default() }
    }
    fn from(&self, from: &'m str) -> Firsts<'m> {
        if let Some(firsts) = self.known.borrow().get(from) {
            return firsts.clone();
        }
        let (mut firsts, mut queue) = (HashMap::new(), VecDeque::from([from]));
        while let Some(cur) = queue.pop_front() {
            for t in self.out.get(cur).into_iter().flatten() {
                if !firsts.contains_key(t.to.0.as_str()) {
                    firsts.insert(t.to.0.as_str(), *t);
                    queue.push_back(&t.to.0);
                }
            }
        }
        self.known.borrow_mut().entry(from).or_insert(Rc::new(firsts)).clone()
    }
    fn gets(&self, from: &'m str, to: &str) -> bool {
        from == to || self.from(from).contains_key(to)
    }
    /// For each state that one of `lost` gets to, the first of them that does.
    fn roots(&self, lost: impl Iterator<Item = &'m str>) -> HashMap<&'m str, &'m str> {
        let mut roots = HashMap::new();
        for root in lost {
            // Wherever a state with a root gets to, the root got first.
            let mut todo = if roots.contains_key(root) { vec![] } else { vec![root] };
            while let Some(x) = todo.pop() {
                for t in self.out.get(x).into_iter().flatten() {
                    let to = t.to.0.as_str();
                    if !roots.contains_key(to) {
                        roots.insert(to, root);
                        todo.push(to);
                    }
                }
            }
        }
        roots
    }
    /// The shortest way.
    fn path(&self, from: &'m str, to: &str) -> Option<Vec<&'m Trans>> {
        let firsts = self.from(from);
        let mut path = vec![*firsts.get(to)?];
        while path[path.len() - 1].from.0 != from {
            path.push(firsts[path[path.len() - 1].from.0.as_str()]);
        }
        path.reverse();
        Some(path)
    }
    fn work(&self) -> usize {
        self.known.borrow().values().map(|f| f.len()).sum()
    }
}
