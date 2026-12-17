//! Recursive-descent parser. Stops at the first syntax error (E01xx); `recover` goes on from there.

use crate::ast::*;
use crate::diag::{Diag, Span};
use crate::lexer::{lex, Tok, Token};
use crate::repair::{self, Want};

pub fn parse(src: &str) -> Result<Vec<Item>, Diag> {
    parse_tokens(src, lex(src)?)
}

pub fn parse_tokens(src: &str, toks: Vec<Token>) -> Result<Vec<Item>, Diag> {
    Parser { src, toks, pos: 0 }.program()
}

struct Parser<'a> {
    src: &'a str,
    toks: Vec<Token>,
    pos: usize,
}

type PResult<T> = Result<T, Diag>;

impl Parser<'_> {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }
    fn prev_span(&self) -> Span {
        self.toks[self.pos.saturating_sub(1)].span
    }
    fn bump(&mut self) -> Token {
        let t = self.toks[self.pos].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn is_p(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::Punct(x) if *x == p)
    }
    fn is_kw(&self, k: &str) -> bool {
        matches!(self.peek(), Tok::Kw(x) if *x == k)
    }
    fn err<T>(&self, want: Want) -> PResult<T> {
        Err(repair::syntax(self.src, &self.toks, self.pos, want))
    }
    fn expect_p(&mut self, p: &'static str) -> PResult<Span> {
        if self.is_p(p) {
            Ok(self.bump().span)
        } else {
            self.err(Want::Punct(p))
        }
    }
    fn expect_kw(&mut self, k: &'static str) -> PResult<Span> {
        if self.is_kw(k) {
            Ok(self.bump().span)
        } else {
            self.err(Want::Kw(k))
        }
    }
    fn ident(&mut self) -> PResult<(String, Span)> {
        if let Tok::Ident(s) = self.peek().clone() {
            Ok((s, self.bump().span))
        } else {
            self.err(Want::Name)
        }
    }
    fn uident(&mut self) -> PResult<(String, Span)> {
        if let Tok::UIdent(s) = self.peek().clone() {
            Ok((s, self.bump().span))
        } else {
            self.err(Want::Upper)
        }
    }
    fn string(&mut self) -> PResult<String> {
        if let Tok::Str(s) = self.peek().clone() {
            self.bump();
            Ok(s)
        } else {
            self.err(Want::Text)
        }
    }

    fn program(&mut self) -> PResult<Vec<Item>> {
        let mut items = vec![];
        loop {
            let mut doc = vec![];
            while let Tok::Doc(d) = self.peek().clone() {
                doc.push(d);
                self.bump();
            }
            if matches!(self.peek(), Tok::Eof) {
                if !doc.is_empty() {
                    self.pos -= doc.len();
                    return self.err(Want::Item);
                }
                break;
            }
            let item = match self.peek() {
                Tok::Kw("type") => Item::Type(self.type_decl(doc)?),
                Tok::Kw("fn") | Tok::Kw("tool") => Item::Fn(self.fn_decl(doc)?),
                Tok::Kw("extern") => Item::Extern(self.extern_decl(doc)?),
                Tok::Kw("effect") => Item::Effect(self.effect_decl(doc)?),
                Tok::Kw("machine") => Item::Machine(self.machine(doc)?),
                Tok::Kw("rule") => Item::Rule(self.rule(doc)?),
                Tok::Kw("test") => Item::Test(self.test()?),
                Tok::Kw("eval") => Item::Eval(self.eval(doc)?),
                _ => return self.err(Want::Item),
            };
            items.push(item);
        }
        Ok(items)
    }

    fn ty(&mut self) -> PResult<TypeExpr> {
        let Tok::UIdent(name) = self.peek().clone() else { return self.err(Want::Type) };
        let span = self.bump().span;
        let mut args = vec![];
        let mut end = span;
        if self.is_p("<") {
            self.bump();
            args.push(self.ty()?);
            while self.is_p(",") {
                self.bump();
                args.push(self.ty()?);
            }
            end = self.expect_p(">")?;
        }
        Ok(TypeExpr { name, args, span: span.to(end) })
    }

    fn field(&mut self) -> PResult<Param> {
        let (name, s) = self.ident()?;
        self.expect_p(":")?;
        let ty = self.ty()?;
        let span = s.to(ty.span);
        Ok(Param { name, ty, span })
    }

    fn type_decl(&mut self, doc: Vec<String>) -> PResult<TypeDecl> {
        self.expect_kw("type")?;
        let (name, name_span) = self.uident()?;
        self.expect_p("=")?;
        let body = if self.is_p("{") {
            self.bump();
            let mut fields = vec![self.field()?];
            while self.is_p(",") {
                self.bump();
                if self.is_p("}") {
                    break;
                }
                fields.push(self.field()?);
            }
            self.expect_p("}")?;
            TypeBody::Record(fields)
        } else {
            let mut vs = vec![self.variant()?];
            while self.is_p("|") {
                self.bump();
                vs.push(self.variant()?);
            }
            TypeBody::Sum(vs)
        };
        Ok(TypeDecl { name, name_span, body, doc })
    }

    fn variant(&mut self) -> PResult<Variant> {
        let (name, s) = self.uident()?;
        let mut fields = vec![];
        let mut end = s;
        if self.is_p("(") {
            self.bump();
            fields.push(self.ty()?);
            while self.is_p(",") {
                self.bump();
                fields.push(self.ty()?);
            }
            end = self.expect_p(")")?;
        }
        Ok(Variant { name, fields, span: s.to(end) })
    }

    fn effect_decl(&mut self, doc: Vec<String>) -> PResult<EffectDecl> {
        let s = self.expect_kw("effect")?;
        let (name, name_span) = self.ident()?;
        Ok(EffectDecl { name, name_span, span: s.to(name_span), doc })
    }

    fn extern_decl(&mut self, doc: Vec<String>) -> PResult<FnDecl> {
        self.expect_kw("extern")?;
        self.expect_kw("fn")?;
        let (name, name_span, params, ret, uses) = self.signature()?;
        let body = Expr { kind: ExprKind::Unit, span: Span::at(self.prev_span().end) };
        Ok(FnDecl { tool: false, name, name_span, params, ret, uses, requires: vec![], ensures: vec![], body, doc })
    }

    #[allow(clippy::type_complexity)]
    fn signature(&mut self) -> PResult<(String, Span, Vec<Param>, TypeExpr, Option<Uses>)> {
        let (name, name_span) = self.ident()?;
        self.expect_p("(")?;
        let mut params = vec![];
        if !self.is_p(")") {
            params.push(self.field()?);
            while self.is_p(",") {
                self.bump();
                params.push(self.field()?);
            }
        }
        self.expect_p(")")?;
        self.expect_p("->")?;
        let ret = self.ty()?;
        let mut uses = None;
        if self.is_kw("uses") {
            let s = self.bump().span;
            self.expect_p("{")?;
            let mut effects = vec![];
            if !self.is_p("}") {
                effects.push(self.ident()?);
                while self.is_p(",") {
                    self.bump();
                    effects.push(self.ident()?);
                }
            }
            let e = self.expect_p("}")?;
            uses = Some(Uses { effects, span: s.to(e) });
        }
        Ok((name, name_span, params, ret, uses))
    }

    fn fn_decl(&mut self, doc: Vec<String>) -> PResult<FnDecl> {
        let tool = self.is_kw("tool");
        self.bump();
        let (name, name_span, params, ret, uses) = self.signature()?;
        let mut requires = vec![];
        let mut ensures = vec![];
        loop {
            if self.is_kw("requires") {
                self.bump();
                requires.push(self.expr(true)?);
            } else if self.is_kw("ensures") {
                self.bump();
                ensures.push(self.expr(true)?);
            } else {
                break;
            }
        }
        if !self.is_p("{") {
            return self.err(Want::Body("to start the function body"));
        }
        let body = self.block()?;
        Ok(FnDecl { tool, name, name_span, params, ret, uses, requires, ensures, body, doc })
    }

    fn ulist(&mut self) -> PResult<Vec<(String, Span)>> {
        let mut v = vec![self.uident()?];
        while self.is_p(",") {
            self.bump();
            v.push(self.uident()?);
        }
        Ok(v)
    }

    fn machine(&mut self, doc: Vec<String>) -> PResult<Machine> {
        self.expect_kw("machine")?;
        let (name, name_span) = self.uident()?;
        self.expect_p("{")?;
        self.expect_kw("states")?;
        let states = self.ulist()?;
        self.expect_kw("initial")?;
        let initial = self.uident()?;
        self.expect_kw("final")?;
        let finals = self.ulist()?;
        let mut trans = vec![];
        let mut nevers = vec![];
        loop {
            if self.is_kw("on") {
                let s = self.bump().span;
                let (event, _) = self.ident()?;
                self.expect_p(":")?;
                let from = self.uident()?;
                self.expect_p("->")?;
                let to = self.uident()?;
                let span = s.to(to.1);
                trans.push(Trans { event, from, to, span });
            } else if self.is_kw("never") {
                let s = self.bump().span;
                let from = self.uident()?;
                self.expect_p("~>")?;
                let to = self.uident()?;
                let span = s.to(to.1);
                nevers.push(Never { from, to, span });
            } else {
                break;
            }
        }
        if !self.is_p("}") {
            return self.err(Want::Line);
        }
        self.bump();
        Ok(Machine { name, name_span, states, initial, finals, trans, nevers, doc })
    }

    fn rule(&mut self, doc: Vec<String>) -> PResult<Rule> {
        let s = self.expect_kw("rule")?;
        let name = self.string()?;
        self.expect_p(":")?;
        self.expect_kw("forbid")?;
        self.expect_kw("effect")?;
        let effect = self.ident()?;
        self.expect_kw("in")?;
        let glob = self.string()?;
        Ok(Rule { name, effect, glob, span: s.to(self.prev_span()), doc })
    }

    fn test(&mut self) -> PResult<Test> {
        let s = self.expect_kw("test")?;
        let name = self.string()?;
        let mut using = None;
        if self.is_kw("using") {
            let start = self.bump().span;
            self.expect_p("{")?;
            let mut swaps = vec![self.swap()?];
            while self.is_p(",") {
                self.bump();
                swaps.push(self.swap()?);
            }
            let end = self.expect_p("}")?;
            using = Some(Using { swaps, span: start.to(end) });
        }
        if !self.is_p("{") {
            return self.err(Want::Body("to start the test body"));
        }
        let body = self.block()?;
        let span = s.to(body.span);
        Ok(Test { name, using, body, span })
    }

    fn eval(&mut self, doc: Vec<String>) -> PResult<Eval> {
        let s = self.expect_kw("eval")?;
        let name_span = self.toks[self.pos].span;
        let name = self.string()?;
        self.expect_p("{")?;
        let mut entries = vec![];
        loop {
            let (key, key_span) = self.ident()?;
            self.expect_p(":")?;
            // `[(` opens a list of cases, or a list whose first item is in parentheses.
            let at = self.pos;
            let value = match self.cases() {
                Ok((c, s)) if self.is_p(",") || self.is_p("}") => EvalValue::Cases(c, s),
                Err(e) if key == "cases" => return Err(e),
                _ => {
                    self.pos = at;
                    EvalValue::Expr(self.expr(false)?)
                }
            };
            let comma = self.is_p(",");
            if comma {
                self.bump();
            }
            entries.push(EvalEntry { key, key_span, value, span: key_span.to(self.prev_span()) });
            if self.is_p("}") {
                break;
            }
            if !comma {
                return self.err(Want::Punct(","));
            }
        }
        let end = self.bump().span;
        Ok(Eval { name, name_span, entries, span: s.to(end), doc })
    }

    fn cases(&mut self) -> PResult<(Vec<EvalCase>, Span)> {
        let start = self.expect_p("[")?;
        let mut cases = vec![];
        // At least one, or `[]` would be a list of cases and an empty list both.
        while cases.is_empty() || !self.is_p("]") {
            let open = self.expect_p("(")?;
            let input = self.expr(false)?;
            self.expect_p(",")?;
            let expected = self.expr(false)?;
            let close = self.expect_p(")")?;
            cases.push(EvalCase { input, expected, span: open.to(close) });
            if !self.is_p("]") {
                self.expect_p(",")?;
            }
        }
        let end = self.bump().span;
        Ok((cases, start.to(end)))
    }

    fn swap(&mut self) -> PResult<Swap> {
        let target = self.ident()?;
        self.expect_p("=")?;
        Ok(Swap { target, with: self.ident()? })
    }

    fn block(&mut self) -> PResult<Expr> {
        let s = self.expect_p("{")?;
        let mut stmts = vec![];
        loop {
            if self.is_kw("let") {
                let ls = self.bump().span;
                let (name, _) = self.ident()?;
                let ty = if self.is_p(":") {
                    self.bump();
                    Some(self.ty()?)
                } else {
                    None
                };
                self.expect_p("=")?;
                let e = self.expr(false)?;
                let semi = self.expect_p(";")?;
                stmts.push(Stmt::Let(name, ty, e, ls.to(semi)));
                continue;
            }
            if self.is_p("}") {
                return self.err(Want::Tail);
            }
            let e = self.expr(false)?;
            if self.is_p(";") {
                self.bump();
                stmts.push(Stmt::Expr(e));
                continue;
            }
            if !self.is_p("}") {
                return self.err(Want::End);
            }
            let end = self.bump().span;
            return Ok(Expr { kind: ExprKind::Block(stmts, Box::new(e)), span: s.to(end) });
        }
    }

    /// `no_struct`: in `if`/`match` heads and contracts, `UIDENT {` is not a record literal.
    fn expr(&mut self, no_struct: bool) -> PResult<Expr> {
        if self.is_kw("if") {
            let s = self.bump().span;
            let c = self.expr(true)?;
            if !self.is_p("{") {
                return self.err(Want::Body("after `if` condition"));
            }
            let t = self.block()?;
            self.expect_kw("else")?;
            let e = if self.is_kw("if") { self.expr(no_struct)? } else { self.block()? };
            let span = s.to(e.span);
            return Ok(Expr { kind: ExprKind::If(Box::new(c), Box::new(t), Box::new(e)), span });
        }
        if self.is_kw("match") {
            let s = self.bump().span;
            let scrut = self.expr(true)?;
            self.expect_p("{")?;
            let mut arms = vec![];
            loop {
                if self.is_p("}") && !arms.is_empty() {
                    break;
                }
                let pat = self.pattern()?;
                self.expect_p("=>")?;
                let body = self.expr(false)?;
                arms.push(Arm { pat, body });
                if self.is_p(",") {
                    self.bump();
                } else {
                    break;
                }
            }
            let e = self.expect_p("}")?;
            return Ok(Expr { kind: ExprKind::Match(Box::new(scrut), arms), span: s.to(e) });
        }
        self.binary(0, no_struct)
    }

    fn pattern(&mut self) -> PResult<Pattern> {
        if self.is_p("_") {
            return Ok(Pattern::Wild(self.bump().span));
        }
        let Tok::UIdent(name) = self.peek().clone() else { return self.err(Want::Pattern) };
        let s = self.bump().span;
        let mut binds = vec![];
        let mut end = s;
        if self.is_p("(") {
            self.bump();
            loop {
                if self.is_p("_") {
                    self.bump();
                    binds.push("_".to_string());
                } else if let Tok::Ident(n) = self.peek().clone() {
                    self.bump();
                    binds.push(n);
                } else {
                    return self.err(Want::Binding);
                }
                if self.is_p(",") {
                    self.bump();
                } else {
                    break;
                }
            }
            end = self.expect_p(")")?;
        }
        Ok(Pattern::Ctor(name, binds, s.to(end)))
    }

    fn binop(&self) -> Option<(BinOp, u8)> {
        let Tok::Punct(p) = self.peek() else { return None };
        Some(match *p {
            "||" => (BinOp::Or, 1),
            "&&" => (BinOp::And, 2),
            "==" => (BinOp::Eq, 3),
            "!=" => (BinOp::Ne, 3),
            "<" => (BinOp::Lt, 4),
            "<=" => (BinOp::Le, 4),
            ">" => (BinOp::Gt, 4),
            ">=" => (BinOp::Ge, 4),
            "+" => (BinOp::Add, 5),
            "-" => (BinOp::Sub, 5),
            "*" => (BinOp::Mul, 6),
            "/" => (BinOp::Div, 6),
            _ => return None,
        })
    }

    fn binary(&mut self, min: u8, ns: bool) -> PResult<Expr> {
        let mut lhs = self.unary(ns)?;
        while let Some((op, prec)) = self.binop() {
            if prec <= min {
                break;
            }
            self.bump();
            let rhs = self.binary(prec, ns)?;
            let span = lhs.span.to(rhs.span);
            lhs = Expr { kind: ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), span };
        }
        Ok(lhs)
    }

    fn unary(&mut self, ns: bool) -> PResult<Expr> {
        if self.is_p("!") || self.is_p("-") {
            let t = self.bump();
            let op = if t.tok == Tok::Punct("!") { UnOp::Not } else { UnOp::Neg };
            let e = self.unary(ns)?;
            let span = t.span.to(e.span);
            return Ok(Expr { kind: ExprKind::Unary(op, Box::new(e)), span });
        }
        self.postfix(ns)
    }

    fn postfix(&mut self, ns: bool) -> PResult<Expr> {
        let mut e = self.primary(ns)?;
        loop {
            if self.is_p("(") {
                self.bump();
                let mut args = vec![];
                if !self.is_p(")") {
                    args.push(self.expr(false)?);
                    while self.is_p(",") {
                        self.bump();
                        args.push(self.expr(false)?);
                    }
                }
                let end = self.expect_p(")")?;
                let span = e.span.to(end);
                e = Expr { kind: ExprKind::Call(Box::new(e), args), span };
            } else if self.is_p(".") {
                self.bump();
                let (name, s) = match self.peek().clone() {
                    Tok::Ident(n) | Tok::UIdent(n) => (n, self.bump().span),
                    _ => return self.err(Want::Member),
                };
                let span = e.span.to(s);
                e = Expr { kind: ExprKind::Field(Box::new(e), name), span };
            } else if self.is_p("?") {
                let end = self.bump().span;
                let span = e.span.to(end);
                e = Expr { kind: ExprKind::Try(Box::new(e)), span };
            } else {
                break;
            }
        }
        Ok(e)
    }

    fn primary(&mut self, ns: bool) -> PResult<Expr> {
        let t = self.toks[self.pos].clone();
        let mk = |kind, span| Ok(Expr { kind, span });
        match t.tok {
            Tok::Int(i) => {
                self.bump();
                mk(ExprKind::Int(i), t.span)
            }
            Tok::Str(s) => {
                self.bump();
                mk(ExprKind::Str(s), t.span)
            }
            Tok::Kw("true") => {
                self.bump();
                mk(ExprKind::Bool(true), t.span)
            }
            Tok::Kw("false") => {
                self.bump();
                mk(ExprKind::Bool(false), t.span)
            }
            Tok::Ident(n) => {
                self.bump();
                mk(ExprKind::Var(n), t.span)
            }
            Tok::UIdent(n) => {
                self.bump();
                if !ns && self.is_p("{") {
                    self.bump();
                    let mut fields = vec![];
                    loop {
                        let (f, _) = self.ident()?;
                        self.expect_p(":")?;
                        let v = self.expr(false)?;
                        fields.push((f, v));
                        if self.is_p(",") {
                            self.bump();
                            if self.is_p("}") {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    let end = self.expect_p("}")?;
                    return mk(ExprKind::Record(n, fields), t.span.to(end));
                }
                mk(ExprKind::Upper(n), t.span)
            }
            Tok::Punct("(") => {
                self.bump();
                if self.is_p(")") {
                    let end = self.bump().span;
                    return mk(ExprKind::Unit, t.span.to(end));
                }
                let mut e = self.expr(false)?;
                let end = self.expect_p(")")?;
                e.span = t.span.to(end);
                Ok(e)
            }
            Tok::Punct("[") => {
                self.bump();
                let mut items = vec![];
                if !self.is_p("]") {
                    items.push(self.expr(false)?);
                    while self.is_p(",") {
                        self.bump();
                        if self.is_p("]") {
                            break;
                        }
                        items.push(self.expr(false)?);
                    }
                }
                let end = self.expect_p("]")?;
                mk(ExprKind::List(items), t.span.to(end))
            }
            Tok::Punct("{") => self.block(),
            _ => self.err(Want::Value),
        }
    }
}
