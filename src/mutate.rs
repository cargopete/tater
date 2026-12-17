//! Source-preserving mutation candidates. Tests and postconditions remain the oracle.
use crate::ast::*;
use crate::diag::Span;

#[derive(Debug)]
pub struct Mutant {
    pub owner: String,
    pub span: Span,
    pub replacement: String,
}
impl Mutant {
    pub fn apply(&self, src: &str) -> String {
        format!("{}{}{}", &src[..self.span.start], self.replacement, &src[self.span.end..])
    }
}

pub fn candidates(src: &str, items: &[Item], glob: &str) -> Vec<Mutant> {
    let mut out = vec![];
    for item in items {
        match item {
            Item::Fn(f) if crate::check::glob_match(glob, &f.name) => {
                for r in &f.requires {
                    let start = src[..r.span.start].rfind("requires").unwrap();
                    out.push(Mutant { owner: f.name.clone(), span: Span::new(start, r.span.end), replacement: String::new() });
                }
                walk(src, &f.name, &f.body, &mut out);
            }
            Item::Machine(m) if crate::check::glob_match(glob, &m.name) => {
                for t in &m.trans {
                    for (state, _) in &m.states {
                        if state != &t.to.0 {
                            out.push(Mutant { owner: m.name.clone(), span: t.to.1, replacement: state.clone() });
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}
fn walk(src: &str, owner: &str, e: &Expr, out: &mut Vec<Mutant>) {
    let mut add = |span, replacement: String| out.push(Mutant { owner: owner.into(), span, replacement });
    match &e.kind {
        ExprKind::Binary(op, a, b) => {
            let replacement = match op {
                BinOp::Add => Some("-"),
                BinOp::Sub => Some("+"),
                BinOp::Eq => Some("!="),
                BinOp::Ne => Some("=="),
                BinOp::Lt => Some(">="),
                BinOp::Le => Some(">"),
                BinOp::Gt => Some("<="),
                BinOp::Ge => Some("<"),
                _ => None,
            };
            if let Some(r) = replacement {
                let tokens = crate::lexer::lex(&src[a.span.end..b.span.start]).unwrap();
                if let Some(t) = tokens.iter().find(|t| matches!(&t.tok, crate::lexer::Tok::Punct(p) if *p == op.as_str())) {
                    add(Span::new(a.span.end + t.span.start, a.span.end + t.span.end), r.into());
                }
            }
            walk(src, owner, a, out);
            walk(src, owner, b, out);
        }
        ExprKind::If(c, a, b) => {
            add(c.span, format!("!({})", &src[c.span.start..c.span.end]));
            for x in [c, a, b] {
                walk(src, owner, x, out);
            }
        }
        ExprKind::Record(_, fields) => {
            for (_, x) in fields {
                walk(src, owner, x, out);
            }
        }
        ExprKind::Field(x, _) | ExprKind::Try(x) | ExprKind::Unary(_, x) => walk(src, owner, x, out),
        ExprKind::Call(x, args) => {
            walk(src, owner, x, out);
            for a in args {
                walk(src, owner, a, out);
            }
        }
        ExprKind::Match(x, arms) => {
            walk(src, owner, x, out);
            for a in arms {
                walk(src, owner, &a.body, out);
            }
        }
        ExprKind::Block(stmts, tail) => {
            for s in stmts {
                let (Stmt::Let(_, _, x, _) | Stmt::Expr(x)) = s;
                walk(src, owner, x, out);
            }
            walk(src, owner, tail, out);
        }
        ExprKind::List(xs) => {
            for x in xs {
                walk(src, owner, x, out);
            }
        }
        _ => {}
    }
}
