//! Breaks a tato program one small edit at a time. Every edit that applies is produced: nothing is sampled.

use tato::ast::*;
use tato::check::glob_match;
use tato::diag::Span;

#[derive(Clone)]
pub struct Mutant {
    /// The function or machine that was changed.
    pub place: String,
    /// Byte offset of the change in the original source.
    pub at: usize,
    pub kind: &'static str,
    pub before: String,
    pub after: String,
    edits: Vec<(Span, String)>,
}

impl Mutant {
    pub fn apply(&self, src: &str) -> String {
        apply_all(src, &[self])
    }
    pub fn line(&self, src: &str) -> usize {
        src[..self.at].matches('\n').count() + 1
    }
    /// One line that names this mutant and no other.
    pub fn id(&self, src: &str) -> String {
        let col = self.at - src[..self.at].rfind('\n').map_or(0, |i| i + 1) + 1;
        let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        format!("{}:{}:{} | {} | {} | {}", self.place, self.line(src), col, self.kind, flat(&self.before), flat(&self.after))
    }
}

/// Applies several mutants at once. They must not overlap.
pub fn apply_all(src: &str, ms: &[&Mutant]) -> String {
    let mut edits: Vec<&(Span, String)> = ms.iter().flat_map(|m| m.edits.iter()).collect();
    edits.sort_by_key(|e| e.0.start);
    let (mut out, mut pos) = (String::new(), 0);
    for (s, text) in edits {
        assert!(s.start >= pos, "overlapping mutants");
        out.push_str(&src[pos..s.start]);
        out.push_str(text);
        pos = s.end;
    }
    out.push_str(&src[pos..]);
    out
}

struct Walk<'a> {
    src: &'a str,
    place: String,
    out: Vec<Mutant>,
}

/// All mutants of the functions matching `glob` and of every machine. Contracts, rules, `never` lines and tests are
/// the specification, so they are left alone.
pub fn mutants(src: &str, items: &[Item], glob: &str) -> Vec<Mutant> {
    let mut w = Walk { src, place: String::new(), out: vec![] };
    for it in items {
        match it {
            Item::Fn(f) if glob_match(glob, &f.name) => {
                w.place = f.name.clone();
                let open = Span::at(f.body.span.start + 1);
                w.push("read the clock", open, " time.now();".into(), String::new());
                w.expr(&f.body);
            }
            Item::Machine(m) => {
                w.place = format!("machine {}", m.name);
                w.machine(m);
            }
            _ => {}
        }
    }
    w.out.sort_by_key(|m| m.at);
    w.out
}

/// A `+` chain with a string literal in it.
fn is_text(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Str(_) => true,
        ExprKind::Binary(BinOp::Add, l, r) => is_text(l) || is_text(r),
        _ => false,
    }
}

impl Walk<'_> {
    fn text(&self, s: Span) -> String {
        self.src[s.start..s.end].to_string()
    }

    fn push(&mut self, kind: &'static str, span: Span, after: String, before: String) {
        self.out.push(Mutant { place: self.place.clone(), at: span.start, kind, before, after: after.trim().to_string(), edits: vec![(span, after)] });
    }

    fn swap_op(&mut self, l: &Expr, r: &Expr, kind: &'static str, from: BinOp, to: &str) {
        let gap = &self.src[l.span.end..r.span.start];
        let Some(i) = gap.find(from.as_str()) else { return };
        let start = l.span.end + i;
        let span = Span::new(start, start + from.as_str().len());
        let (lt, rt) = (self.text(l.span), self.text(r.span));
        self.out.push(Mutant {
            place: self.place.clone(),
            at: start,
            kind,
            before: format!("{} {} {}", lt, from.as_str(), rt),
            after: format!("{} {} {}", lt, to, rt),
            edits: vec![(span, to.to_string())],
        });
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Int(n) => self.push("change a constant", e.span, (n + 1).to_string(), n.to_string()),
            ExprKind::Bool(b) => self.push("change a constant", e.span, (!b).to_string(), b.to_string()),
            ExprKind::Binary(op, l, r) => {
                use BinOp::*;
                let (negated, shifted) = match op {
                    Eq => (Some("!="), None),
                    Ne => (Some("=="), None),
                    Lt => (Some(">="), Some("<=")),
                    Le => (Some(">"), Some("<")),
                    Gt => (Some("<="), Some(">=")),
                    Ge => (Some("<"), Some(">")),
                    _ => (None, None),
                };
                if let Some(to) = negated {
                    self.swap_op(l, r, "flip a comparison", *op, to);
                }
                if let Some(to) = shifted {
                    self.swap_op(l, r, "off by one", *op, to);
                }
                match op {
                    // `-` on Text type-checks nowhere; counting it would only flatter the compiler.
                    Add if !is_text(e) => self.swap_op(l, r, "swap + and -", *op, "-"),
                    Sub => self.swap_op(l, r, "swap + and -", *op, "+"),
                    And => self.swap_op(l, r, "swap && and ||", *op, "||"),
                    Or => self.swap_op(l, r, "swap && and ||", *op, "&&"),
                    _ => {}
                }
                self.expr(l);
                self.expr(r);
            }
            ExprKind::Unary(op, inner) => {
                if *op == UnOp::Not {
                    self.push("drop a !", e.span, self.text(inner.span), self.text(e.span));
                }
                self.expr(inner);
            }
            ExprKind::Fold(_, xs, _, initial, body) => {
                self.expr(xs);
                self.expr(initial);
                self.expr(body);
            }
            ExprKind::If(c, t, f) => {
                // A negated comparison is already covered by "flip a comparison".
                if !matches!(&c.kind, ExprKind::Binary(op, ..) if !matches!(op, BinOp::And | BinOp::Or)) {
                    let t = self.text(c.span);
                    self.push("take the wrong branch", c.span, format!("!({})", t), t);
                }
                self.expr(c);
                self.expr(t);
                self.expr(f);
            }
            ExprKind::Match(s, arms) => {
                self.expr(s);
                for (i, a) in arms.iter().enumerate() {
                    if arms.len() > 1 {
                        let own = a.pat.span().to(a.body.span);
                        // Take the separating comma with the arm.
                        let cut =
                            if i + 1 < arms.len() { Span::new(own.start, arms[i + 1].pat.span().start) } else { Span::new(arms[i - 1].body.span.end, own.end) };
                        self.out.push(Mutant {
                            place: self.place.clone(),
                            at: own.start,
                            kind: "forget a case",
                            before: format!("{} => ..", self.text(a.pat.span())),
                            after: String::new(),
                            edits: vec![(cut, String::new())],
                        });
                    }
                    self.expr(&a.body);
                }
            }
            ExprKind::Call(callee, args) => {
                for p in args.windows(2) {
                    let (a, b) = (self.text(p[0].span), self.text(p[1].span));
                    if a != b {
                        self.out.push(Mutant {
                            place: self.place.clone(),
                            at: p[0].span.start,
                            kind: "swap two arguments",
                            before: format!("{}(.. {}, {} ..)", self.text(callee.span), a, b),
                            after: format!("{}(.. {}, {} ..)", self.text(callee.span), b, a),
                            edits: vec![(p[0].span, b), (p[1].span, a)],
                        });
                    }
                }
                for a in args {
                    self.expr(a);
                }
            }
            ExprKind::Block(stmts, tail) => {
                for s in stmts {
                    match s {
                        Stmt::Let(_, _, v, _) => self.expr(v),
                        Stmt::Expr(x) => self.expr(x),
                    }
                }
                self.expr(tail);
            }
            ExprKind::Record(_, fs) => fs.iter().for_each(|(_, v)| self.expr(v)),
            ExprKind::List(v) => v.iter().for_each(|x| self.expr(x)),
            ExprKind::Field(b, _) | ExprKind::Try(b) => self.expr(b),
            ExprKind::Str(_) | ExprKind::Unit | ExprKind::Var(_) | ExprKind::Upper(_) => {}
        }
    }

    fn machine(&mut self, m: &Machine) {
        for t in &m.trans {
            let line = self.text(t.span);
            self.push("delete a transition", t.span, String::new(), line.clone());
            for (s, _) in m.states.iter().filter(|(s, _)| *s != t.to.0) {
                self.push("rewire a transition", t.to.1, s.clone(), String::new());
                let last = self.out.last_mut().unwrap();
                last.before = line.clone();
                last.after = format!("on {}: {} -> {}", t.event, t.from.0, s);
            }
        }
    }
}
