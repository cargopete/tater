//! Import-free core Wasm for the JIT scalar subset. Values use the native word ABI.
use crate::jit::{
    ir::{Arith, Cmp, Expr, Kind, Stmt},
    lower,
};
use wasm_encoder::{BlockType, CodeSection, ExportKind, ExportSection, Function, FunctionSection, Instruction as I, Module, TypeSection, ValType};

/// Compile one entry and its dependencies. Unsupported code fails closed; no host imports exist.
/// The source must pass the checker. The sole export has the requested name and i64 arguments/result.
pub fn compile(src: &str, entry: &str) -> Result<Vec<u8>, String> {
    let (items, diagnostics) = crate::check_source(src);
    if !diagnostics.is_empty() {
        return Err("source does not type-check".into());
    }
    let items = items.ok_or("source does not parse")?;
    let p = lower::lower(src, &items, 1);
    let root = p.funcs.iter().position(|(n, _)| n == entry).ok_or("unknown entry")?;
    let mut pending = vec![root];
    let mut selected = vec![];
    while let Some(i) = pending.pop() {
        if selected.contains(&i) {
            continue;
        }
        let f = p.funcs[i].1.as_ref().map_err(|e| format!("{}: {}", p.funcs[i].0, e.why))?;
        if items.iter().any(|item| matches!(item, crate::ast::Item::Fn(f) if f.name == p.funcs[i].0 && !f.declared_effects().is_empty())) {
            return Err(format!("{}: effects are not supported", p.funcs[i].0));
        }
        selected.push(i);
        pending.extend(f.callees.iter().map(|(i, _)| *i));
    }
    let mut ids = vec![0; p.funcs.len()];
    for (id, i) in selected.iter().enumerate() {
        ids[*i] = id as u32;
    }
    let mut types = TypeSection::new();
    let mut funcs = FunctionSection::new();
    let mut code = CodeSection::new();
    for (id, i) in selected.iter().enumerate() {
        let f = p.funcs[*i].1.as_ref().unwrap();
        types.ty().function(vec![ValType::I64; f.params.len() + 1], [ValType::I64]);
        funcs.function(id as u32);
        let mut c = Compiler { ops: vec![], next: f.n_locals as u32 + 1, ids: &ids, level: 0, depth: f.params.len() as u32 };
        c.emit(I::Loop(BlockType::Empty));
        c.get(c.depth);
        c.emit(I::I64Const(crate::interp::MAX_DEPTH as i64));
        c.emit(I::I64GtS);
        c.trap_if();
        for (e, _) in &f.requires {
            c.expr(e);
            c.emit(I::I64Eqz);
            c.trap_if();
        }
        c.get(c.depth);
        c.emit(I::I64Const(1));
        c.emit(I::I64Add);
        c.emit(I::LocalSet(c.depth));
        c.expr(&f.body);
        c.emit(I::LocalSet(c.local(f.result)));
        c.get(c.depth);
        c.emit(I::I64Const(1));
        c.emit(I::I64Sub);
        c.emit(I::LocalSet(c.depth));
        for (e, _) in &f.ensures {
            c.expr(e);
            c.emit(I::I64Eqz);
            c.trap_if();
        }
        c.get(c.local(f.result));
        c.emit(I::Return);
        c.emit(I::End);
        c.emit(I::Unreachable);
        c.emit(I::End);
        let mut body = Function::new([(c.next - f.params.len() as u32 - 1, ValType::I64)]);
        for op in c.ops {
            body.instruction(&op);
        }
        code.function(&body);
    }
    let f = p.funcs[root].1.as_ref().unwrap();
    let wrapper = selected.len() as u32;
    types.ty().function(vec![ValType::I64; f.params.len()], [ValType::I64]);
    funcs.function(wrapper);
    let mut body = Function::new([]);
    for i in 0..f.params.len() {
        body.instruction(&I::LocalGet(i as u32));
    }
    body.instruction(&I::I64Const(0));
    body.instruction(&I::Call(ids[root]));
    body.instruction(&I::End);
    code.function(&body);
    let mut exports = ExportSection::new();
    exports.export(entry, ExportKind::Func, wrapper);
    let mut module = Module::new();
    module.section(&types);
    module.section(&funcs);
    module.section(&exports);
    module.section(&code);
    Ok(module.finish())
}
struct Compiler<'a> {
    ops: Vec<I<'static>>,
    next: u32,
    ids: &'a [u32],
    level: u32,
    depth: u32,
}
impl Compiler<'_> {
    fn emit(&mut self, i: I<'static>) {
        self.ops.push(i);
    }
    fn get(&mut self, i: u32) {
        self.emit(I::LocalGet(i));
    }
    fn local(&self, i: usize) -> u32 {
        i as u32 + u32::from(i as u32 >= self.depth)
    }
    fn temp(&mut self) -> u32 {
        let n = self.next;
        self.next += 1;
        n
    }
    fn trap_if(&mut self) {
        self.emit(I::If(BlockType::Empty));
        self.emit(I::Unreachable);
        self.emit(I::End);
    }
    fn branch(&mut self, a: &Expr, b: &Expr) {
        self.emit(I::If(BlockType::Result(ValType::I64)));
        self.level += 1;
        self.expr(a);
        self.emit(I::Else);
        self.expr(b);
        self.level -= 1;
        self.emit(I::End);
    }
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            Kind::Const(v) => self.emit(I::I64Const(*v)),
            Kind::Local(i) => self.get(self.local(*i)),
            Kind::Not(a) => {
                self.expr(a);
                self.emit(I::I64Eqz);
                self.emit(I::I64ExtendI32U);
            }
            Kind::Neg(a, _) => {
                self.expr(a);
                let t = self.temp();
                self.emit(I::LocalTee(t));
                self.emit(I::I64Const(i64::MIN));
                self.emit(I::I64Eq);
                self.trap_if();
                self.emit(I::I64Const(0));
                self.get(t);
                self.emit(I::I64Sub);
            }
            Kind::Arith(op, a, b, _) => {
                self.expr(a);
                let l = self.temp();
                self.emit(I::LocalSet(l));
                self.expr(b);
                let r = self.temp();
                self.emit(I::LocalSet(r));
                self.get(l);
                self.get(r);
                self.emit(match op {
                    Arith::Add => I::I64Add,
                    Arith::Sub => I::I64Sub,
                    Arith::Mul => I::I64Mul,
                });
                let v = self.temp();
                self.emit(I::LocalSet(v));
                match op {
                    Arith::Add | Arith::Sub => {
                        self.get(l);
                        self.get(v);
                        self.emit(I::I64Xor);
                        self.get(r);
                        self.get(if matches!(op, Arith::Add) { v } else { l });
                        self.emit(I::I64Xor);
                        self.emit(I::I64And);
                        self.emit(I::I64Const(0));
                        self.emit(I::I64LtS);
                        self.trap_if();
                    }
                    Arith::Mul => {
                        self.get(l);
                        self.emit(I::I64Eqz);
                        self.emit(I::If(BlockType::Empty));
                        self.emit(I::Else);
                        // MIN / -1 traps even though the wrapped product would otherwise hide overflow.
                        self.get(v);
                        self.get(l);
                        self.emit(I::I64DivS);
                        self.get(r);
                        self.emit(I::I64Ne);
                        self.trap_if();
                        self.emit(I::End);
                    }
                }
                self.get(v);
            }
            Kind::Div { l, r, .. } => {
                self.expr(l);
                self.expr(r);
                self.emit(I::I64DivS);
            }
            Kind::Cmp(op, a, b) => {
                self.expr(a);
                self.expr(b);
                self.emit(match op {
                    Cmp::Eq => I::I64Eq,
                    Cmp::Ne => I::I64Ne,
                    Cmp::Lt => I::I64LtS,
                    Cmp::Le => I::I64LeS,
                    Cmp::Gt => I::I64GtS,
                    Cmp::Ge => I::I64GeS,
                });
                self.emit(I::I64ExtendI32U);
            }
            Kind::If(c, a, b) => {
                self.expr(c);
                self.emit(I::I64Const(0));
                self.emit(I::I64Ne);
                self.branch(a, b);
            }
            Kind::And(a, b) | Kind::Or(a, b) => {
                self.expr(a);
                self.emit(I::I64Const(0));
                self.emit(I::I64Ne);
                let constant = Expr { ty: e.ty, kind: Kind::Const(i64::from(matches!(e.kind, Kind::Or(..)))) };
                if matches!(e.kind, Kind::And(..)) {
                    self.branch(b, &constant);
                } else {
                    self.branch(&constant, b);
                }
            }
            Kind::Block(stmts, tail) => {
                for s in stmts {
                    match s {
                        Stmt::Let(i, v) => {
                            self.expr(v);
                            self.emit(I::LocalSet(self.local(*i)));
                        }
                        Stmt::Expr(v) => {
                            self.expr(v);
                            self.emit(I::Drop);
                        }
                    }
                }
                self.expr(tail);
            }
            Kind::Call { func, args, .. } => {
                for a in args {
                    self.expr(a);
                }
                self.get(self.depth);
                self.emit(I::Call(self.ids[*func]));
            }
            Kind::Loop { args, .. } => {
                for a in args {
                    self.expr(a);
                }
                for i in (0..args.len()).rev() {
                    self.emit(I::LocalSet(i as u32));
                }
                self.emit(I::Br(self.level));
            }
            Kind::Assert(a, _) => {
                self.expr(a);
                self.emit(I::I64Eqz);
                self.trap_if();
                self.emit(I::I64Const(0));
            }
            Kind::Trap(_) => self.emit(I::Unreachable),
            Kind::Match { scrut, arms, default } => {
                self.expr(scrut);
                let t = self.temp();
                self.emit(I::LocalSet(t));
                for (v, a) in arms {
                    self.get(t);
                    self.emit(I::I64Const(*v));
                    self.emit(I::I64Eq);
                    self.emit(I::If(BlockType::Result(ValType::I64)));
                    self.level += 1;
                    self.expr(a);
                    self.emit(I::Else);
                }
                if let Some(d) = default {
                    self.expr(d);
                } else {
                    self.emit(I::Unreachable);
                }
                for _ in arms {
                    self.level -= 1;
                    self.emit(I::End);
                }
            }
        }
    }
}
