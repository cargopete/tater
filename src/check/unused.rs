use crate::ast::*;
use crate::diag::{Diag, Edit, Fix, Span};

struct Binding {
    name: String,
    span: Span,
    used: bool,
}

pub(super) fn check(src: &str, items: &[Item]) -> Vec<Diag> {
    let mut bindings = vec![];
    for item in items {
        let mut env = vec![];
        match item {
            Item::Fn(f) => {
                for p in &f.params {
                    bind(&p.name, p.span.start, &mut bindings, &mut env);
                }
                for c in &f.requires {
                    expr(src, c, &mut bindings, &mut env);
                }
                let mut contract_env = env.clone();
                bind("result", 0, &mut bindings, &mut contract_env);
                bindings.last_mut().unwrap().used = true;
                for c in &f.ensures {
                    expr(src, c, &mut bindings, &mut contract_env);
                }
                expr(src, &f.body, &mut bindings, &mut env);
            }
            Item::Test(t) => expr(src, &t.body, &mut bindings, &mut env),
            _ => {}
        }
    }
    bindings
        .into_iter()
        .filter(|b| !b.used && !b.name.starts_with('_'))
        .map(|b| {
            let mut prefix = "_".to_string();
            while src.contains(&format!("{}{}", prefix, b.name)) {
                prefix.push('_');
            }
            Diag::error(
                "E0212",
                b.span,
                format!("name `{}` is never used", b.name),
                vec![Fix::suggested("mark the name intentionally unused", vec![Edit::insert(b.span.start, prefix)])],
            )
        })
        .collect()
}

fn bind(name: &str, start: usize, bindings: &mut Vec<Binding>, env: &mut Vec<usize>) {
    env.push(bindings.len());
    bindings.push(Binding { name: name.into(), span: Span::new(start, start + name.len()), used: false });
}

fn expr(src: &str, e: &Expr, bindings: &mut Vec<Binding>, env: &mut Vec<usize>) {
    let mark = env.len();
    match &e.kind {
        ExprKind::Var(n) => {
            if let Some(i) = env.iter().rev().find(|i| bindings[**i].name == *n) {
                bindings[*i].used = true;
            }
        }
        ExprKind::Block(stmts, tail) => {
            for stmt in stmts {
                match stmt {
                    Stmt::Let(n, _, value, span) => {
                        expr(src, value, bindings, env);
                        let start = name_span(src, Span::new(span.start + 3, value.span.start), n).start;
                        bind(n, start, bindings, env);
                    }
                    Stmt::Expr(e) => expr(src, e, bindings, env),
                }
            }
            expr(src, tail, bindings, env);
        }
        ExprKind::Match(value, arms) => {
            expr(src, value, bindings, env);
            for arm in arms {
                if let Pattern::Ctor(_, names, span) = &arm.pat {
                    let mut pos = src[span.start..span.end].find('(').map(|i| span.start + i + 1).unwrap_or(span.end);
                    for n in names {
                        let at = name_span(src, Span::new(pos, span.end), n);
                        bind(n, at.start, bindings, env);
                        pos = at.end;
                    }
                }
                expr(src, &arm.body, bindings, env);
                env.truncate(mark);
            }
        }
        ExprKind::Call(f, args) => {
            expr(src, f, bindings, env);
            for a in args {
                expr(src, a, bindings, env);
            }
        }
        ExprKind::Record(_, fields) => {
            for (_, v) in fields {
                expr(src, v, bindings, env);
            }
        }
        ExprKind::List(xs) => {
            for x in xs {
                expr(src, x, bindings, env);
            }
        }
        ExprKind::Field(x, _) | ExprKind::Try(x) | ExprKind::Unary(_, x) => expr(src, x, bindings, env),
        ExprKind::Binary(_, a, b) => {
            expr(src, a, bindings, env);
            expr(src, b, bindings, env);
        }
        ExprKind::If(a, b, c) => {
            expr(src, a, bindings, env);
            expr(src, b, bindings, env);
            expr(src, c, bindings, env);
        }
        _ => {}
    }
    env.truncate(mark);
}

fn name_span(src: &str, span: Span, name: &str) -> Span {
    crate::lexer::lex(&src[span.start..span.end])
        .ok()
        .and_then(|tokens| {
            tokens.into_iter().find(|t| matches!(&t.tok, crate::lexer::Tok::Ident(n) if n == name) || name == "_" && t.tok == crate::lexer::Tok::Punct("_"))
        })
        .map(|t| Span::new(span.start + t.span.start, span.start + t.span.end))
        .unwrap_or(Span::new(span.start, span.start + name.len()))
}
