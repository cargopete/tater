//! Versioned wire format, independent of Rust enum layout.
use crate::ast::*;
use crate::check::{self, Annotations};
use crate::diag::{LineMap, Span};
use serde_json::{json, Value};
use std::collections::HashMap;

pub const AST_VERSION: u32 = 1;

/// Returns the document and whether syntax errors were encountered.
pub fn ast(src: &str, typed: bool) -> (Value, bool) {
    let (items, spans, errors) = crate::parser::partial(src);
    let mut out = Export { lines: LineMap::new(src), info: typed.then(|| check::annotate(src, &items)), globals: HashMap::new(), locals: vec![] };
    if typed {
        for item in &items {
            out.declare(item);
        }
    }
    let mut children: Vec<_> = items.iter().zip(spans).map(|(item, span)| out.item(item, span)).collect();
    for d in &errors {
        let mut node = out.node("Error", d.span, vec![]);
        node["code"] = json!(d.code);
        node["message"] = json!(d.message);
        children.push(node);
    }
    children.sort_by_key(|n| n["span"]["start"]["byte"].as_u64());
    let mut root = out.node("Program", Span::new(0, src.len()), children);
    root["ast_version"] = json!(AST_VERSION);
    root["typed"] = json!(typed);
    (root, !errors.is_empty())
}

struct Export {
    lines: LineMap,
    info: Option<Annotations>,
    globals: HashMap<String, Span>,
    locals: Vec<(String, Span)>,
}

impl Export {
    fn declare(&mut self, item: &Item) {
        let (name, span) = match item {
            Item::Fn(f) => (&f.name, f.name_span),
            Item::Type(t) => {
                match &t.body {
                    TypeBody::Record(fields) => {
                        for f in fields {
                            self.globals.insert(format!("{}.{}", t.name, f.name), f.span);
                        }
                    }
                    TypeBody::Sum(variants) => {
                        for v in variants {
                            self.globals.insert(v.name.clone(), v.span);
                            self.globals.insert(format!("{}.{}", t.name, v.name), v.span);
                        }
                    }
                }
                (&t.name, t.name_span)
            }
            Item::Machine(m) => {
                for (s, span) in &m.states {
                    self.globals.insert(s.clone(), *span);
                    self.globals.insert(format!("{}.{}", m.name, s), *span);
                }
                for t in &m.trans {
                    self.globals.entry(format!("{}.{}", m.name, t.event)).or_insert(t.span);
                }
                (&m.name, m.name_span)
            }
            _ => return,
        };
        self.globals.insert(name.clone(), span);
    }

    fn node(&self, kind: &str, span: Span, children: Vec<Value>) -> Value {
        // Move subtrees into place without serializing them again at every level.
        let mut n = json!({"kind":kind,"span":self.lines.jspan(span)});
        n["children"] = Value::Array(children);
        n
    }

    fn named(&self, kind: &str, name: &str, span: Span, children: Vec<Value>) -> Value {
        let mut n = self.node(kind, span, children);
        n["name"] = json!(name);
        n
    }

    fn resolve(&self, n: &mut Value, name: &str) {
        if self.info.is_none() {
            return;
        }
        let local = self.locals.iter().rev().find(|(k, _)| k == name).map(|(_, s)| s);
        n["definition"] = match local.or_else(|| self.globals.get(name)) {
            Some(s) => json!(self.lines.jspan(*s)),
            None if check::HOST_NS.contains(&name)
                || check::HOST.contains(&name)
                || check::EFFECTS.contains(&name)
                || matches!(
                    name,
                    "Int" | "Text" | "Bool" | "Unit" | "Option" | "List" | "Result" | "Some" | "None" | "Ok" | "Err" | "assert" | "is_ok" | "is_err" | "todo"
                ) =>
            {
                json!("builtin")
            }
            None => Value::Null,
        };
    }

    fn ty(&self, t: &TypeExpr) -> Value {
        let mut n = self.named("TypeRef", &t.name, t.span, t.args.iter().map(|a| self.ty(a)).collect());
        self.resolve(&mut n, &t.name);
        n
    }

    fn param(&self, p: &Param) -> Value {
        self.named("Param", &p.name, p.span, vec![self.ty(&p.ty)])
    }

    fn item(&mut self, item: &Item, span: Span) -> Value {
        let mut children = vec![];
        let (kind, name, doc) = match item {
            Item::Fn(f) => {
                for p in &f.params {
                    children.push(self.param(p));
                    self.locals.push((p.name.clone(), p.span));
                }
                children.push(self.ty(&f.ret));
                if let Some(u) = &f.uses {
                    children.push(self.node("Uses", u.span, u.effects.iter().map(|(e, s)| self.reference("Effect", e, *s, e)).collect()));
                }
                for e in &f.requires {
                    let child = self.expr(e);
                    children.push(self.node("Requires", e.span, vec![child]));
                }
                self.locals.push(("result".into(), f.ret.span));
                for e in &f.ensures {
                    let child = self.expr(e);
                    children.push(self.node("Ensures", e.span, vec![child]));
                }
                self.locals.pop();
                children.push(self.expr(&f.body));
                self.locals.clear();
                (if f.tool { "Tool" } else { "Fn" }, &f.name, &f.doc)
            }
            Item::Type(t) => {
                match &t.body {
                    TypeBody::Record(fields) => children.extend(fields.iter().map(|p| self.param(p))),
                    TypeBody::Sum(vs) => {
                        for v in vs {
                            children.push(self.named("Variant", &v.name, v.span, v.fields.iter().map(|t| self.ty(t)).collect()));
                        }
                    }
                }
                ("Type", &t.name, &t.doc)
            }
            Item::Machine(m) => {
                let state = |kind, (name, s): &(String, Span)| self.reference(kind, name, *s, &format!("{}.{}", m.name, name));
                children.extend(m.states.iter().map(|(name, s)| self.named("State", name, *s, vec![])));
                children.push(state("Initial", &m.initial));
                children.extend(m.finals.iter().map(|s| state("Final", s)));
                for t in &m.trans {
                    children.push(self.named("Transition", &t.event, t.span, vec![state("From", &t.from), state("To", &t.to)]));
                }
                for t in &m.nevers {
                    children.push(self.node("Never", t.span, vec![state("From", &t.from), state("To", &t.to)]));
                }
                ("Machine", &m.name, &m.doc)
            }
            Item::Rule(r) => {
                let mut n = self.named("Rule", &r.name, span, vec![self.reference("Effect", &r.effect.0, r.effect.1, &r.effect.0)]);
                n["glob"] = json!(r.glob);
                n["doc"] = json!(r.doc);
                return n;
            }
            Item::Test(t) => {
                let body = self.expr(&t.body);
                return self.named("Test", &t.name, span, vec![body]);
            }
        };
        let mut n = self.named(kind, name, span, children);
        n["doc"] = json!(doc);
        n
    }

    fn reference(&self, kind: &str, name: &str, span: Span, key: &str) -> Value {
        let mut n = self.named(kind, name, span, vec![]);
        self.resolve(&mut n, key);
        n
    }

    fn expr(&mut self, e: &Expr) -> Value {
        use ExprKind::*;
        let mut children = vec![];
        let kind = match &e.kind {
            Int(_) => "Int",
            Str(_) => "Str",
            Bool(_) => "Bool",
            Unit => "Unit",
            Var(_) => "Var",
            Upper(_) => "Upper",
            Record(_, fields) => {
                children.extend(fields.iter().map(|(_, v)| self.expr(v)));
                "Record"
            }
            Field(base, _) => {
                children.push(self.expr(base));
                "Field"
            }
            Call(c, args) => {
                children.push(self.expr(c));
                children.extend(args.iter().map(|a| self.expr(a)));
                "Call"
            }
            Try(v) => {
                children.push(self.expr(v));
                "Try"
            }
            Unary(_, v) => {
                children.push(self.expr(v));
                "Unary"
            }
            Binary(_, a, b) => {
                children.extend([self.expr(a), self.expr(b)]);
                "Binary"
            }
            If(c, t, f) => {
                children.extend([self.expr(c), self.expr(t), self.expr(f)]);
                "If"
            }
            Match(v, arms) => {
                children.push(self.expr(v));
                for a in arms {
                    let mark = self.locals.len();
                    let s = a.pat.span();
                    let pat = match &a.pat {
                        Pattern::Wild(_) => self.node("Wild", s, vec![]),
                        Pattern::Ctor(name, binds, _) => {
                            let mut p = self.reference("Ctor", name, s, name);
                            p["bindings"] = json!(binds);
                            self.locals.extend(binds.iter().filter(|b| *b != "_").map(|b| (b.clone(), s)));
                            p
                        }
                    };
                    let body = self.expr(&a.body);
                    children.push(self.node("Arm", s.to(a.body.span), vec![pat, body]));
                    self.locals.truncate(mark);
                }
                "Match"
            }
            Block(stmts, tail) => {
                let mark = self.locals.len();
                for stmt in stmts {
                    children.push(match stmt {
                        Stmt::Expr(v) => self.expr(v),
                        Stmt::Let(name, ty, v, s) => {
                            let mut parts: Vec<_> = ty.iter().map(|t| self.ty(t)).collect();
                            parts.push(self.expr(v));
                            self.locals.push((name.clone(), *s));
                            self.named("Let", name, *s, parts)
                        }
                    });
                }
                children.push(self.expr(tail));
                self.locals.truncate(mark);
                "Block"
            }
            List(vs) => {
                children.extend(vs.iter().map(|v| self.expr(v)));
                "List"
            }
        };
        let mut n = self.node(kind, e.span, children);
        n["expression"] = json!(true);
        if let Some(info) = &self.info {
            n["type"] = json!(info.types.get(&e.span).unwrap_or(&check::Ty::Unknown).to_string());
            if matches!(e.kind, Call(..)) {
                n["effects"] = json!(info.effects.get(&e.span).map(Vec::as_slice).unwrap_or_default());
                // Callees are not first-class values. Show the instantiated signature.
                let args = n["children"].as_array().unwrap()[1..].iter().map(|a| a["type"].as_str().unwrap()).collect::<Vec<_>>().join(", ");
                n["children"][0]["type"] = json!(format!("fn({args}) -> {}", n["type"].as_str().unwrap()));
            }
        }
        match &e.kind {
            Int(v) => n["value"] = json!(v),
            Str(v) => n["value"] = json!(v),
            Bool(v) => n["value"] = json!(v),
            Var(name) | Upper(name) | Record(name, _) => {
                n["name"] = json!(name);
                self.resolve(&mut n, name);
                if let Record(_, fields) = &e.kind {
                    n["fields"] = json!(fields.iter().map(|(k, _)| k).collect::<Vec<_>>());
                    if self.info.is_some() {
                        n["field_definitions"] =
                            Value::Array(fields.iter().map(|(k, _)| json!(self.globals.get(&format!("{name}.{k}")).map(|s| self.lines.jspan(*s)))).collect());
                    }
                }
            }
            Field(base, name) => {
                n["name"] = json!(name);
                if let Some(info) = &self.info {
                    let owner = match &base.kind {
                        Var(ns) | Upper(ns) if !info.types.contains_key(&base.span) => {
                            n["children"][0]["type"] = json!(ns);
                            ns.clone()
                        }
                        _ => n["children"][0]["type"].as_str().unwrap().to_string(),
                    };
                    self.resolve(&mut n, &format!("{owner}.{name}"));
                }
            }
            Unary(op, _) => {
                n["operator"] = json!(match op {
                    UnOp::Neg => "-",
                    UnOp::Not => "!",
                })
            }
            Binary(op, _, _) => n["operator"] = json!(op.as_str()),
            _ => {}
        }
        n
    }
}
