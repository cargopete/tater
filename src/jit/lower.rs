//! Checked AST -> IR. A function outside the subset gets a reason instead and stays on the interpreter.

use super::ir::*;
use super::{split, threads_for};
use crate::ast::{self, BinOp, ExprKind, FnDecl, Item, Pattern, TypeBody, TypeExpr, UnOp};
use crate::diag::Span;
use std::collections::HashMap;

pub const MAX_PARAMS: usize = 16;

/// Bounds the native frame: ten thousand of them have to fit on the interpreter's stack.
const MAX_NODES: usize = 4000;

/// Bounds the recursion of lowering and codegen themselves.
const MAX_NEST: usize = 256;

type L<T> = Result<T, Unsupported>;

fn no<T>(span: Span, why: impl Into<String>) -> L<T> {
    Err(Unsupported { span, why: why.into() })
}

struct Sig {
    params: Vec<Ty>,
    ret: Ty,
}

struct Lower<'a> {
    src: &'a str,
    enum_ids: HashMap<&'a str, usize>,
    variants: HashMap<&'a str, (usize, i64)>,
    fns: HashMap<&'a str, usize>,
    sigs: Vec<L<Sig>>,
}

/// Functions a thread needs to be worth starting. Lowering one takes a microsecond or two.
const LOWER_MIN: usize = 256;

/// Assumes the program checked clean.
pub fn lower(src: &str, items: &[Item], max_threads: usize) -> Program {
    let mut enums = vec![];
    let mut lw = Lower { src, enum_ids: HashMap::new(), variants: HashMap::new(), fns: HashMap::new(), sigs: vec![] };
    for it in items {
        let (name, variants): (&str, Vec<&str>) = match it {
            Item::Type(t) => match &t.body {
                TypeBody::Sum(vs) if vs.iter().all(|v| v.fields.is_empty()) => (&t.name, vs.iter().map(|v| v.name.as_str()).collect()),
                _ => continue,
            },
            Item::Machine(m) => (&m.name, m.states.iter().map(|s| s.0.as_str()).collect()),
            _ => continue,
        };
        lw.enum_ids.insert(name, enums.len());
        for (i, v) in variants.iter().enumerate() {
            lw.variants.insert(v, (enums.len(), i as i64));
        }
        enums.push(variants.iter().map(|v| v.to_string()).collect());
    }
    let decls: Vec<&FnDecl> = items.iter().filter_map(|it| if let Item::Fn(f) = it { Some(f) } else { None }).collect();
    for (i, f) in decls.iter().enumerate() {
        lw.fns.insert(&f.name, i);
        let sig = lw.sig(f);
        lw.sigs.push(sig);
    }
    let indexed: Vec<(usize, &FnDecl)> = decls.into_iter().enumerate().collect();
    let parts = split(&indexed, threads_for(indexed.len(), LOWER_MIN, max_threads), |part| {
        part.iter().map(|(i, f)| (f.name.clone(), lw.func(*i, f))).collect::<Vec<_>>()
    });
    let mut funcs: Vec<(String, L<Func>)> = parts.into_iter().flatten().collect();
    // Cycles involving different functions use the interpreter trampoline.
    let graph: Vec<Vec<usize>> = funcs.iter().map(|(_, f)| f.as_ref().map(|f| f.callees.iter().map(|(c, _)| *c).collect()).unwrap_or_default()).collect();
    for i in 0..funcs.len() {
        let mut pending = graph[i].iter().copied().filter(|c| *c != i).collect::<Vec<_>>();
        let mut seen = vec![false; funcs.len()];
        while let Some(c) = pending.pop() {
            if c == i {
                if let Ok(f) = &funcs[i].1 {
                    funcs[i].1 = no(f.traps[0].span, "mutual recursion uses the interpreter trampoline");
                }
                break;
            }
            if !seen[c] {
                seen[c] = true;
                pending.extend(&graph[c]);
            }
        }
    }
    demote_callers(&mut funcs);
    Program { enums, funcs }
}

/// Native code never calls back into the interpreter, so a function that calls an interpreted one is interpreted too.
fn demote_callers(funcs: &mut [(String, L<Func>)]) {
    let mut callers: Vec<Vec<(usize, Span)>> = vec![vec![]; funcs.len()];
    let mut work = vec![];
    for (i, (_, f)) in funcs.iter().enumerate() {
        match f {
            Ok(f) => f.callees.iter().for_each(|(c, site)| callers[*c].push((i, f.sites[*site]))),
            Err(_) => work.push(i),
        }
    }
    while let Some(c) = work.pop() {
        for (i, span) in std::mem::take(&mut callers[c]) {
            if funcs[i].1.is_ok() {
                funcs[i].1 = no(span, format!("calls `{}`, which is interpreted", funcs[c].0));
                work.push(i);
            }
        }
    }
}

impl<'a> Lower<'a> {
    fn ty(&self, t: &TypeExpr) -> Option<Ty> {
        Some(match t.name.as_str() {
            "Int" => Ty::Int,
            "Bool" => Ty::Bool,
            "Unit" => Ty::Unit,
            n => Ty::Enum(*self.enum_ids.get(n)?),
        })
    }

    fn sig(&self, f: &FnDecl) -> L<Sig> {
        if f.params.len() > MAX_PARAMS {
            return no(f.name_span, format!("has more than {} parameters", MAX_PARAMS));
        }
        let mut params = vec![];
        for p in &f.params {
            match self.ty(&p.ty) {
                Some(t) => params.push(t),
                None => return no(p.span, format!("parameter `{}` has type `{}`, which needs a heap", p.name, p.ty)),
            }
        }
        match self.ty(&f.ret) {
            Some(ret) => Ok(Sig { params, ret }),
            None => no(f.ret.span, format!("returns `{}`, which needs a heap", f.ret)),
        }
    }

    fn text(&self, s: Span) -> &str {
        &self.src[s.start..s.end]
    }

    fn func(&self, me: usize, f: &FnDecl) -> L<Func> {
        let sig = self.sigs[me].as_ref().map_err(|u| u.clone())?;
        let mut cx = Cx {
            lw: self,
            me,
            env: vec![],
            n_locals: 0,
            nodes: 0,
            nest: 0,
            sites: vec![],
            callees: vec![],
            loops: false,
            traps: vec![Trap::too_deep(f.name_span)],
        };
        let params: Vec<(String, Ty)> = f.params.iter().map(|p| p.name.clone()).zip(sig.params.iter().copied()).collect();
        for (n, t) in &params {
            cx.bind(n, *t);
        }
        let mut requires = vec![];
        for r in &f.requires {
            let msg = format!("contract `requires {}` of `{}` failed", self.text(r.span), f.name);
            requires.push((cx.expr(r, false)?, cx.trap("E0403", r.span, msg, TrapKind::Requires)));
        }
        // With an `ensures` there is work left after the call, so no call is in tail position.
        let body = cx.expr(&f.body, f.ensures.is_empty())?;
        let result = cx.bind("result", sig.ret);
        let mut ensures = vec![];
        for en in &f.ensures {
            let msg = format!("contract `ensures {}` of `{}` failed", self.text(en.span), f.name);
            ensures.push((cx.expr(en, false)?, cx.trap("E0404", en.span, msg, TrapKind::Ensures)));
        }
        Ok(Func {
            params,
            ret: sig.ret,
            n_locals: cx.n_locals,
            requires,
            ensures,
            result,
            body,
            traps: cx.traps,
            sites: cx.sites,
            callees: cx.callees,
            loops: cx.loops,
        })
    }
}

/// State for lowering one function.
struct Cx<'a> {
    lw: &'a Lower<'a>,
    me: usize,
    env: Vec<(String, LocalId, Ty)>,
    n_locals: usize,
    nodes: usize,
    nest: usize,
    traps: Vec<Trap>,
    sites: Vec<Span>,
    callees: Vec<(usize, SiteId)>,
    loops: bool,
}

impl Cx<'_> {
    fn bind(&mut self, name: &str, ty: Ty) -> LocalId {
        let id = self.n_locals;
        self.n_locals += 1;
        self.env.push((name.to_string(), id, ty));
        id
    }

    fn trap(&mut self, code: &'static str, span: Span, msg: impl Into<String>, kind: TrapKind) -> TrapId {
        self.traps.push(Trap { code, span, msg: msg.into(), kind });
        self.traps.len() - 1
    }

    fn overflow(&mut self, span: Span) -> TrapId {
        self.trap("E0406", span, "integer overflow", TrapKind::Plain)
    }

    fn expr(&mut self, e: &ast::Expr, tail: bool) -> L<Expr> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return no(e.span, "the function is too large");
        }
        if self.nest == MAX_NEST {
            return no(e.span, "an expression is nested too deeply");
        }
        self.nest += 1;
        let r = self.kind(e, tail);
        self.nest -= 1;
        let (ty, kind) = r?;
        Ok(Expr { ty, kind })
    }

    fn boxed(&mut self, e: &ast::Expr) -> L<Box<Expr>> {
        Ok(Box::new(self.expr(e, false)?))
    }

    fn variant(&self, name: &str, span: Span) -> L<(Ty, Kind)> {
        match self.lw.variants.get(name) {
            Some((id, tag)) => Ok((Ty::Enum(*id), Kind::Const(*tag))),
            None => no(span, format!("`{}` needs a heap", name)),
        }
    }

    fn kind(&mut self, e: &ast::Expr, tail: bool) -> L<(Ty, Kind)> {
        Ok(match &e.kind {
            ExprKind::Int(i) => (Ty::Int, Kind::Const(*i)),
            ExprKind::Bool(b) => (Ty::Bool, Kind::Const(*b as i64)),
            ExprKind::Unit => (Ty::Unit, Kind::Const(0)),
            ExprKind::Str(_) => return no(e.span, "`Text` needs a heap"),
            ExprKind::Record(n, _) => return no(e.span, format!("record `{}` needs a heap", n)),
            ExprKind::List(_) => return no(e.span, "`List` needs a heap"),
            ExprKind::Try(_) => return no(e.span, "`?` needs `Result`, which needs a heap"),
            ExprKind::Var(n) => match self.env.iter().rev().find(|(k, _, _)| k == n) {
                Some((_, id, ty)) => (*ty, Kind::Local(*id)),
                None => return no(e.span, format!("unbound name `{}`", n)),
            },
            ExprKind::Upper(n) => self.variant(n, e.span)?,
            ExprKind::Field(base, name) => match &base.kind {
                ExprKind::Upper(_) => self.variant(name, e.span)?,
                _ => return no(e.span, "records need a heap"),
            },
            ExprKind::Unary(UnOp::Not, x) => (Ty::Bool, Kind::Not(self.boxed(x)?)),
            ExprKind::Unary(UnOp::Neg, x) => {
                let x = self.boxed(x)?;
                match x.kind {
                    Kind::Const(i) if i != i64::MIN => (Ty::Int, Kind::Const(-i)),
                    _ => (Ty::Int, Kind::Neg(x, self.overflow(e.span))),
                }
            }
            ExprKind::Binary(op, l, r) => {
                let (l, r) = (self.boxed(l)?, self.boxed(r)?);
                self.binary(*op, l, r, e.span)
            }
            ExprKind::If(c, t, f) => {
                let c = self.boxed(c)?;
                let (t, f) = (self.expr(t, tail)?, self.expr(f, tail)?);
                (join(t.ty, f.ty), Kind::If(c, Box::new(t), Box::new(f)))
            }
            ExprKind::Block(stmts, last) => {
                let mark = self.env.len();
                let mut out = vec![];
                for s in stmts {
                    out.push(match s {
                        ast::Stmt::Let(n, ann, v, span) => {
                            let v = self.expr(v, false)?;
                            let ty = match ann {
                                Some(a) => match self.lw.ty(a) {
                                    Some(t) => t,
                                    None => return no(*span, format!("`{}` has type `{}`, which needs a heap", n, a)),
                                },
                                None => v.ty,
                            };
                            Stmt::Let(self.bind(n, ty), v)
                        }
                        ast::Stmt::Expr(x) => Stmt::Expr(self.expr(x, false)?),
                    });
                }
                let last = self.expr(last, tail)?;
                self.env.truncate(mark);
                (last.ty, Kind::Block(out, Box::new(last)))
            }
            ExprKind::Match(scrut, arms) => {
                let scrut = self.boxed(scrut)?;
                let mut out: Vec<(i64, Expr)> = vec![];
                let mut default = None;
                let mut ty = Ty::Never;
                for arm in arms {
                    let tag = match &arm.pat {
                        Pattern::Wild(_) => None,
                        Pattern::Ctor(n, _, span) => match self.lw.variants.get(n.as_str()) {
                            Some((_, tag)) => Some(*tag),
                            None => return no(*span, format!("matching `{}` needs a heap", n)),
                        },
                    };
                    // The first matching arm wins; later ones are dead code.
                    if tag.is_some_and(|t| out.iter().any(|(o, _)| *o == t)) {
                        continue;
                    }
                    let body = self.expr(&arm.body, tail)?;
                    ty = join(ty, body.ty);
                    match tag {
                        Some(t) => out.push((t, body)),
                        None => {
                            default = Some(Box::new(body));
                            break;
                        }
                    }
                }
                (ty, Kind::Match { scrut, arms: out, default })
            }
            ExprKind::Call(callee, args) => return self.call(e, callee, args, tail),
        })
    }

    fn binary(&mut self, op: BinOp, l: Box<Expr>, r: Box<Expr>, span: Span) -> (Ty, Kind) {
        let cmp = |c, l, r| (Ty::Bool, Kind::Cmp(c, l, r));
        match op {
            BinOp::Add => (Ty::Int, Kind::Arith(Arith::Add, l, r, self.overflow(span))),
            BinOp::Sub => (Ty::Int, Kind::Arith(Arith::Sub, l, r, self.overflow(span))),
            BinOp::Mul => (Ty::Int, Kind::Arith(Arith::Mul, l, r, self.overflow(span))),
            BinOp::Div => {
                let zero = self.trap("E0406", span, "division by zero", TrapKind::Plain);
                (Ty::Int, Kind::Div { l, r, zero, overflow: self.overflow(span) })
            }
            BinOp::Eq => cmp(Cmp::Eq, l, r),
            BinOp::Ne => cmp(Cmp::Ne, l, r),
            BinOp::Lt => cmp(Cmp::Lt, l, r),
            BinOp::Le => cmp(Cmp::Le, l, r),
            BinOp::Gt => cmp(Cmp::Gt, l, r),
            BinOp::Ge => cmp(Cmp::Ge, l, r),
            BinOp::And => (Ty::Bool, Kind::And(l, r)),
            BinOp::Or => (Ty::Bool, Kind::Or(l, r)),
        }
    }

    fn call(&mut self, e: &ast::Expr, callee: &ast::Expr, args: &[ast::Expr], tail: bool) -> L<(Ty, Kind)> {
        let n = match &callee.kind {
            ExprKind::Var(n) => n.as_str(),
            ExprKind::Upper(n) => return no(e.span, format!("`{}(...)` needs a heap", n)),
            ExprKind::Field(base, m) => {
                let ns = match &base.kind {
                    ExprKind::Var(ns) | ExprKind::Upper(ns) => ns.as_str(),
                    _ => "_",
                };
                return no(e.span, format!("calls `{}.{}`, which native code cannot do yet", ns, m));
            }
            _ => return no(e.span, "not a direct call"),
        };
        match n {
            "assert" => {
                let msg = format!("assertion failed: {}", self.lw.text(args[0].span));
                let cond = self.boxed(&args[0])?;
                return Ok((Ty::Unit, Kind::Assert(cond, self.trap("E0405", args[0].span, msg, TrapKind::Plain))));
            }
            "todo" => return Ok((Ty::Never, Kind::Trap(self.trap("E0406", e.span, "reached `todo()`", TrapKind::Plain)))),
            "is_ok" | "is_err" => return no(e.span, format!("`{}` needs `Result`, which needs a heap", n)),
            _ => {}
        }
        let Some(&func) = self.lw.fns.get(n) else { return no(e.span, format!("unknown function `{}`", n)) };
        let Ok(sig) = &self.lw.sigs[func] else { return no(e.span, format!("calls `{}`, which is interpreted", n)) };
        let args = args.iter().map(|a| self.expr(a, false)).collect::<L<Vec<_>>>()?;
        self.sites.push(e.span);
        let site = self.sites.len() - 1;
        if tail && func == self.me {
            self.loops = true;
            return Ok((Ty::Never, Kind::Loop { args, site }));
        }
        if !self.callees.iter().any(|(c, _)| *c == func) {
            self.callees.push((func, site));
        }
        Ok((sig.ret, Kind::Call { func, args, site, tail }))
    }
}

fn join(a: Ty, b: Ty) -> Ty {
    if a == Ty::Never {
        b
    } else {
        a
    }
}
