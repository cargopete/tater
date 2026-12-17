//! The single canonical source layout: four spaces and a 100-column target.

use crate::{ast::*, diag::Diag, parser};

#[derive(Clone)]
enum Doc {
    Text(String),
    Line,
    Hard,
    Soft,
    Comma,
    Seq(Vec<Doc>),
    Nest(Box<Doc>),
    Group(Box<Doc>),
}
use Doc::*;
fn text(s: impl Into<String>) -> Doc {
    Text(s.into())
}
fn seq(xs: Vec<Doc>) -> Doc {
    Seq(xs)
}
fn nest(d: Doc) -> Doc {
    Nest(Box::new(d))
}
fn group(d: Doc) -> Doc {
    Group(Box::new(d))
}
fn join(xs: Vec<Doc>, sep: Doc) -> Doc {
    let mut out = vec![];
    for (i, x) in xs.into_iter().enumerate() {
        if i > 0 {
            out.push(sep.clone());
        }
        out.push(x);
    }
    seq(out)
}
fn list(open: &str, xs: Vec<Doc>, close: &str) -> Doc {
    if xs.is_empty() {
        return text(format!("{open}{close}"));
    }
    group(seq(vec![text(open), nest(seq(vec![Soft, join(xs, seq(vec![text(","), Line])), Comma])), Soft, text(close)]))
}
fn width(d: &Doc) -> usize {
    match d {
        Text(s) => {
            if s.contains('\n') {
                101
            } else {
                s.chars().count()
            }
        }
        Hard => 101,
        Line => 1,
        Soft | Comma => 0,
        Seq(ds) => ds.iter().map(width).sum(),
        Nest(d) | Group(d) => width(d),
    }
}
fn render(d: &Doc, indent: usize, flat: bool, out: &mut String, col: &mut usize) {
    match d {
        Text(s) => {
            out.push_str(s);
            *col += s.chars().count();
        }
        Hard => {
            out.push('\n');
            out.push_str(&" ".repeat(indent));
            *col = indent;
        }
        Line | Soft if !flat => {
            out.push('\n');
            out.push_str(&" ".repeat(indent));
            *col = indent;
        }
        Line => {
            out.push(' ');
            *col += 1;
        }
        Soft => (),
        Comma => {
            if !flat {
                out.push(',');
                *col += 1;
            }
        }
        Seq(ds) => {
            for d in ds {
                render(d, indent, flat, out, col);
            }
        }
        Nest(d) => render(d, indent + 4, flat, out, col),
        Group(d) => render(d, indent, flat || *col + width(d) <= 100, out, col),
    }
}
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\t', "\\t"))
}
fn ty(t: &TypeExpr) -> Doc {
    if t.args.is_empty() {
        text(&t.name)
    } else {
        seq(vec![text(&t.name), list("<", t.args.iter().map(ty).collect(), ">")])
    }
}
fn param(p: &Param) -> Doc {
    seq(vec![text(format!("{}: ", p.name)), ty(&p.ty)])
}
fn paren(d: Doc) -> Doc {
    seq(vec![text("("), d, text(")")])
}
fn expr(e: &Expr) -> Doc {
    match &e.kind {
        ExprKind::Int(n) => text(n.to_string()),
        ExprKind::Str(s) => text(quoted(s)),
        ExprKind::Bool(b) => text(b.to_string()),
        ExprKind::Unit => text("()"),
        ExprKind::Var(n) | ExprKind::Upper(n) => text(n),
        ExprKind::Record(n, fs) => {
            seq(vec![text(format!("{n} ")), list("{", fs.iter().map(|(n, e)| seq(vec![text(format!("{n}: ")), expr(e)])).collect(), "}")])
        }
        ExprKind::List(es) => list("[", es.iter().map(expr).collect(), "]"),
        ExprKind::Field(e, n) => seq(vec![atom(e), text(format!(".{n}"))]),
        ExprKind::Call(e, args) => seq(vec![atom(e), list("(", args.iter().map(expr).collect(), ")")]),
        ExprKind::Try(e) => seq(vec![atom(e), text("?")]),
        ExprKind::Unary(op, e) => seq(vec![
            text(match op {
                UnOp::Not => "!",
                UnOp::Neg => "-",
            }),
            atom(e),
        ]),
        ExprKind::Binary(op, a, b) => seq(vec![atom(a), text(format!(" {} ", op.as_str())), atom(b)]),
        ExprKind::If(c, t, e) => seq(vec![text("if "), paren(expr(c)), text(" "), expr(t), text(" else "), expr(e)]),
        ExprKind::Match(e, arms) => seq(vec![
            text("match "),
            paren(expr(e)),
            text(" {"),
            nest(seq(vec![
                Hard,
                join(
                    arms.iter()
                        .map(|a| {
                            let p = match &a.pat {
                                Pattern::Wild(_) => text("_"),
                                Pattern::Ctor(n, bs, _) => {
                                    if bs.is_empty() {
                                        text(n)
                                    } else {
                                        seq(vec![text(n), list("(", bs.iter().map(text).collect(), ")")])
                                    }
                                }
                            };
                            seq(vec![p, text(" => "), expr(&a.body), text(",")])
                        })
                        .collect(),
                    Hard,
                ),
            ])),
            Hard,
            text("}"),
        ]),
        ExprKind::Block(stmts, tail) => {
            let mut ds: Vec<Doc> = stmts
                .iter()
                .map(|s| match s {
                    Stmt::Expr(e) => seq(vec![expr(e), text(";")]),
                    Stmt::Let(n, t, e, _) => seq(vec![
                        text(format!("let {n}")),
                        t.as_ref().map(|t| seq(vec![text(": "), ty(t)])).unwrap_or(text("")),
                        text(" = "),
                        expr(e),
                        text(";"),
                    ]),
                })
                .collect();
            ds.push(expr(tail));
            seq(vec![text("{"), nest(seq(vec![Hard, join(ds, Hard)])), Hard, text("}")])
        }
    }
}
fn atom(e: &Expr) -> Doc {
    match e.kind {
        ExprKind::Binary(..) | ExprKind::Unary(..) | ExprKind::If(..) | ExprKind::Match(..) => paren(expr(e)),
        _ => expr(e),
    }
}
fn item(i: &Item) -> Doc {
    let (docs, body) =
        match i {
            Item::Type(t) => (
                &t.doc,
                seq(vec![
                    text(format!("type {} = ", t.name)),
                    match &t.body {
                        TypeBody::Record(ps) => list("{", ps.iter().map(param).collect(), "}"),
                        TypeBody::Sum(vs) => join(
                            vs.iter()
                                .map(|v| {
                                    if v.fields.is_empty() {
                                        text(&v.name)
                                    } else {
                                        seq(vec![text(&v.name), list("(", v.fields.iter().map(ty).collect(), ")")])
                                    }
                                })
                                .collect(),
                            text(" | "),
                        ),
                    },
                ]),
            ),
            Item::Fn(f) => {
                let mut ds = vec![
                    text(format!("{} {}", if f.tool { "tool" } else { "fn" }, f.name)),
                    list("(", f.params.iter().map(param).collect(), ")"),
                    text(" -> "),
                    ty(&f.ret),
                ];
                if let Some(u) = &f.uses {
                    ds.extend([text(" uses "), list("{", u.effects.iter().map(|e| text(&e.0)).collect(), "}")]);
                }
                for (kw, es) in [("requires", &f.requires), ("ensures", &f.ensures)] {
                    for e in es {
                        ds.extend([Hard, text(format!("{kw} ")), paren(expr(e))]);
                    }
                }
                ds.extend([text(" "), expr(&f.body)]);
                (&f.doc, seq(ds))
            }
            Item::Test(t) => (&t.doc, seq(vec![text(format!("test {} ", quoted(&t.name))), expr(&t.body)])),
            Item::Rule(r) => (&r.doc, text(format!("rule {}: forbid effect {} in {}", quoted(&r.name), r.effect.0, quoted(&r.glob)))),
            Item::Machine(m) => {
                let names = |keyword: &str, xs: &Vec<(String, crate::diag::Span)>| {
                    group(seq(vec![text(keyword), nest(seq(vec![Line, join(xs.iter().map(|x| text(&x.0)).collect(), seq(vec![text(","), Line])), Comma]))]))
                };
                let mut lines = vec![names("states", &m.states), text(format!("initial {}", m.initial.0)), names("final", &m.finals)];
                lines.extend(m.trans.iter().map(|t| text(format!("on {}: {} -> {}", t.event, t.from.0, t.to.0))));
                lines.extend(m.nevers.iter().map(|n| text(format!("never {} ~> {}", n.from.0, n.to.0))));
                (&m.doc, seq(vec![text(format!("machine {} {{", m.name)), nest(seq(vec![Hard, join(lines, Hard)])), Hard, text("}")]))
            }
        };
    let mut ds = vec![];
    for d in docs {
        ds.extend([text(if d.is_empty() { "///".into() } else { format!("/// {d}") }), Hard]);
    }
    ds.push(body);
    seq(ds)
}

pub fn format(src: &str) -> Result<String, Diag> {
    let items = parser::parse(src)?;
    let mut out = String::new();
    render(&join(items.iter().map(item).collect(), seq(vec![Hard, Hard])), 0, false, &mut out, &mut 0);
    if !items.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn canonical_layout_and_docs() {
        let source = "/// example\n///\ntest \"a\"{let x=1; x+(2*3)}";
        let expected = "/// example\n///\ntest \"a\" {\n    let x = 1;\n    x + (2 * 3)\n}\n";
        assert_eq!(format(source).unwrap(), expected);
        assert_eq!(format(expected).unwrap(), expected);
    }

    #[test]
    fn long_lists_have_one_element_per_line() {
        let value = "a".repeat(60);
        let source = format!("fn main()->List<Text>{{[\"{value}\",\"{value}\"]}}");
        let output = format(&source).unwrap();
        assert!(output.contains(&format!("[\n        \"{value}\",\n        \"{value}\",\n    ]")));
        assert_eq!(format(&output).unwrap(), output);
    }

    #[test]
    fn strings_keep_their_values() {
        let source = "test \"quotes\\\"\" { \"\\n\\t\\\\\\\"é\" }";
        let output = format(source).unwrap();
        assert_eq!(format(&output).unwrap(), output);
        assert!(output.contains("\\n\\t\\\\\\\"é"));
    }
}
