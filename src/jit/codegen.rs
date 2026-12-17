//! IR -> Cranelift IR -> machine code.
//!
//! Internal ABI: `(ctx, depth, args...) -> (value, status)`, every word an i64. `depth` is the caller's call
//! depth, counted exactly as the interpreter counts it. A non-zero status means a trap: the function that hit it
//! has filled in `ctx`, and every caller returns at once. Nothing unwinds and no signal handler is involved.

use super::ir::{self, Arith, Cmp, Expr, Kind, Stmt, TrapId, TrapKind, Ty};
use super::lower::MAX_PARAMS;
use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::types::{I64, I8};
use cranelift_codegen::ir::{
    AbiParam, Block, BlockArg, ExtFuncData, ExternalName, FuncRef, InstBuilder, MemFlagsData, Signature, Type, UserExternalName, UserFuncName, Value,
};
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch};
use cranelift_module::{FuncId, ModuleReloc};
use std::collections::HashMap;

// Words of the context block that native code and `Jit` share.
/// Which trap fired: `func << 32 | trap`.
pub const TRAP: usize = 0;
/// The call it is reported at: `func << 32 | site`, `PENDING` or `NO_SITE`.
pub const SITE: usize = 1;
pub const RET: usize = 2;
/// Arguments on entry; after a failed contract, its arguments and then its result.
pub const VALS: usize = 3;
pub const CTX_WORDS: usize = VALS + MAX_PARAMS + 1;

/// The immediate caller has to fill in the site: only it knows where the call was.
pub const PENDING: i64 = -1;
const NO_SITE: i64 = -2;

const INTERNAL: CallConv = CallConv::Fast;

/// Machine code for one function, ready to be placed.
pub struct Code {
    pub bytes: Vec<u8>,
    pub align: u64,
    pub relocs: Vec<ModuleReloc>,
}

/// Reusable per-thread compiler state.
pub struct Compiler<'i> {
    isa: &'i dyn TargetIsa,
    ctx: Context,
    fbc: FunctionBuilderContext,
}

pub fn signature(arity: usize) -> Signature {
    let mut s = Signature::new(INTERNAL);
    s.params = vec![AbiParam::new(I64); 2 + arity];
    s.returns = vec![AbiParam::new(I64); 2];
    s
}

/// `extern "C" fn(ctx, depth, code) -> status`: loads the arguments from `ctx` and calls `code`.
pub fn entry_signature(isa: &dyn TargetIsa) -> Signature {
    let mut s = Signature::new(isa.default_call_conv());
    s.params = vec![AbiParam::new(I64); 3];
    s.returns = vec![AbiParam::new(I64)];
    s
}

/// The marker for "this expression does not return": its block is already terminated.
struct Diverged;

type E = Result<Value, Diverged>;

fn clif(t: Ty) -> Type {
    match t {
        Ty::Int | Ty::Enum(_) => I64,
        Ty::Bool | Ty::Unit | Ty::Never => I8,
    }
}

fn word(i: usize) -> i32 {
    (i * 8) as i32
}

impl<'i> Compiler<'i> {
    pub fn new(isa: &'i dyn TargetIsa) -> Self {
        Compiler { isa, ctx: Context::new(), fbc: FunctionBuilderContext::new() }
    }

    fn emit(&mut self, id: FuncId) -> Result<Code, String> {
        self.ctx.compile(self.isa, &mut ControlPlane::default()).map_err(|e| format!("{:?}", e))?;
        let code = self.ctx.compiled_code().expect("just compiled");
        let relocs = code.buffer.relocs().iter().map(|r| ModuleReloc::from_mach_reloc(r, &self.ctx.func, id)).collect();
        let out = Code { bytes: code.code_buffer().to_vec(), align: code.buffer.min_alignment as u64, relocs };
        self.ctx.clear();
        Ok(out)
    }

    pub fn entry(&mut self, arity: usize, id: FuncId) -> Result<Code, String> {
        self.ctx.func.signature = entry_signature(self.isa);
        self.ctx.func.name = UserFuncName::user(0, id.as_u32());
        let mut b = FunctionBuilder::new(&mut self.ctx.func, &mut self.fbc);
        let block = b.create_block();
        b.append_block_params_for_function_params(block);
        b.switch_to_block(block);
        let [ctx, depth, code] = *b.block_params(block) else { unreachable!("three parameters") };
        let mut args = vec![ctx, depth];
        for i in 0..arity {
            args.push(b.ins().load(I64, MemFlagsData::trusted(), ctx, word(VALS + i)));
        }
        let sig = b.import_signature(signature(arity));
        let call = b.ins().call_indirect(sig, code, &args);
        let [value, status] = *b.inst_results(call) else { unreachable!("two results") };
        b.ins().store(MemFlagsData::trusted(), value, ctx, word(RET));
        b.ins().return_(&[status]);
        b.seal_all_blocks();
        b.finalize(self.isa.frontend_config());
        self.emit(id)
    }

    /// `ids[i]` is the module's id for function `i`, if it is native.
    pub fn function(&mut self, me: usize, f: &ir::Func, arity: &dyn Fn(usize) -> usize, ids: &[Option<FuncId>]) -> Result<Code, String> {
        let id = ids[me].expect("only native functions are compiled");
        self.ctx.func.signature = signature(f.params.len());
        self.ctx.func.name = UserFuncName::user(0, id.as_u32());
        let mut b = FunctionBuilder::new(&mut self.ctx.func, &mut self.fbc);
        let mut callees = HashMap::new();
        for (c, _) in &f.callees {
            let signature = b.import_signature(signature(arity(*c)));
            let target = ids[*c].expect("callees of native functions are native");
            let name = b.func.declare_imported_user_function(UserExternalName::new(0, target.as_u32()));
            callees.insert(*c, b.import_function(ExtFuncData { name: ExternalName::user(name), signature, colocated: true, patchable: false }));
        }
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let params = b.block_params(entry).to_vec();
        let exit = b.create_block();
        let mut g = Gen {
            f,
            me: (me as i64) << 32,
            callees,
            locals: vec![params[0]; f.n_locals],
            ctx: params[0],
            depth: params[1],
            site: params[0],
            head: entry,
            exit,
            relay: None,
            b,
        };
        g.body(&params[2..]);
        g.b.seal_all_blocks();
        g.b.finalize(self.isa.frontend_config());
        self.emit(id)
    }
}

struct Gen<'a> {
    b: FunctionBuilder<'a>,
    f: &'a ir::Func,
    /// This function's index, shifted into the high half of trap and site ids.
    me: i64,
    callees: HashMap<usize, FuncRef>,
    /// tato has no assignment, so every local is one SSA value.
    locals: Vec<Value>,
    ctx: Value,
    /// Depth that calls made from here are made at: the caller's in contracts, one more in the body.
    depth: Value,
    /// Where this activation was called from, if it was entered by a self tail call.
    site: Value,
    head: Block,
    /// `(trap, site)`: records a trap and returns.
    exit: Block,
    /// `(site)`: a callee trapped; fills in the site if it is pending, and returns.
    relay: Option<Block>,
}

impl Gen<'_> {
    fn body(&mut self, params: &[Value]) {
        let f = self.f;
        let mut args: Vec<Value> = f.params.iter().zip(params).map(|((_, t), v)| self.narrow(*t, *v)).collect();
        self.site = self.b.ins().iconst(I64, PENDING);
        if f.loops {
            self.head = self.b.create_block();
            let init: Vec<BlockArg> = [self.depth, self.site].iter().chain(&args).map(|v| (*v).into()).collect();
            self.b.ins().jump(self.head, &init);
            self.depth = self.b.append_block_param(self.head, I64);
            self.site = self.b.append_block_param(self.head, I64);
            args = f.params.iter().map(|(_, t)| self.b.append_block_param(self.head, clif(*t))).collect();
            self.b.switch_to_block(self.head);
        }
        self.locals[..args.len()].copy_from_slice(&args);
        // A diverging body has no value to check or return, but the exit block is still needed.
        let _ = self.checked_body();
        self.exit_block();
    }

    fn checked_body(&mut self) -> Result<(), Diverged> {
        let f = self.f;
        let outer = self.depth;
        let deep = self.b.ins().icmp_imm_u(IntCC::UnsignedGreaterThan, outer, crate::interp::MAX_DEPTH as i64);
        self.trap_if(deep, 0);
        for (c, trap) in &f.requires {
            let ok = self.expr(c)?;
            self.trap_unless(ok, *trap);
        }
        self.depth = self.b.ins().iadd_imm_s(outer, 1);
        let v = self.expr(&f.body)?;
        self.depth = outer;
        self.locals[f.result] = v;
        for (c, trap) in &f.ensures {
            let ok = self.expr(c)?;
            self.trap_unless(ok, *trap);
        }
        let v = self.widen(f.ret, v);
        let ok = self.b.ins().iconst(I64, 0);
        self.b.ins().return_(&[v, ok]);
        Ok(())
    }

    fn exit_block(&mut self) {
        self.b.switch_to_block(self.exit);
        self.b.set_cold_block(self.exit);
        let trap = self.b.append_block_param(self.exit, I64);
        let site = self.b.append_block_param(self.exit, I64);
        self.b.ins().store(MemFlagsData::trusted(), trap, self.ctx, word(TRAP));
        self.b.ins().store(MemFlagsData::trusted(), site, self.ctx, word(SITE));
        self.return_trapped();
        if let Some(relay) = self.relay {
            self.b.switch_to_block(relay);
            self.b.set_cold_block(relay);
            let site = self.b.append_block_param(relay, I64);
            let cur = self.b.ins().load(I64, MemFlagsData::trusted(), self.ctx, word(SITE));
            let pending = self.b.ins().icmp_imm_s(IntCC::Equal, cur, PENDING);
            let site = self.b.ins().select(pending, site, cur);
            self.b.ins().store(MemFlagsData::trusted(), site, self.ctx, word(SITE));
            self.return_trapped();
        }
    }

    fn return_trapped(&mut self) {
        let value = self.b.ins().iconst(I64, 0);
        let status = self.b.ins().iconst(I64, 1);
        self.b.ins().return_(&[value, status]);
    }

    fn widen(&mut self, t: Ty, v: Value) -> Value {
        if clif(t) == I8 {
            self.b.ins().uextend(I64, v)
        } else {
            v
        }
    }

    fn narrow(&mut self, t: Ty, v: Value) -> Value {
        if clif(t) == I8 {
            self.b.ins().ireduce(I8, v)
        } else {
            v
        }
    }

    fn trap_if(&mut self, cond: Value, trap: TrapId) {
        let (cold, next) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(cond, cold, &[], next, &[]);
        self.trap_block(cold, trap);
        self.b.switch_to_block(next);
    }

    fn trap_unless(&mut self, cond: Value, trap: TrapId) {
        let (cold, next) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(cond, next, &[], cold, &[]);
        self.trap_block(cold, trap);
        self.b.switch_to_block(next);
    }

    fn trap_block(&mut self, block: Block, trap: TrapId) {
        self.b.switch_to_block(block);
        self.b.set_cold_block(block);
        self.trap(trap);
    }

    /// Terminates the current block.
    fn trap(&mut self, trap: TrapId) {
        let f = self.f;
        let kind = f.traps[trap].kind;
        if matches!(kind, TrapKind::Requires | TrapKind::Ensures) {
            let shown = f.params.iter().map(|(_, t)| *t).enumerate().chain((kind == TrapKind::Ensures).then_some((f.result, f.ret)));
            for (i, (local, t)) in shown.enumerate() {
                let v = self.widen(t, self.locals[local]);
                self.b.ins().store(MemFlagsData::trusted(), v, self.ctx, word(VALS + i));
            }
        }
        let site = if kind == TrapKind::Plain { self.b.ins().iconst(I64, NO_SITE) } else { self.site };
        let trap = self.b.ins().iconst(I64, self.me | trap as i64);
        self.b.ins().jump(self.exit, &[trap.into(), site.into()]);
    }

    fn expr(&mut self, e: &Expr) -> E {
        Ok(match &e.kind {
            Kind::Const(i) => self.b.ins().iconst(clif(e.ty), *i),
            Kind::Local(id) => self.locals[*id],
            Kind::Not(x) => {
                let v = self.expr(x)?;
                self.b.ins().icmp_imm_u(IntCC::Equal, v, 0)
            }
            Kind::Neg(x, trap) => {
                let v = self.expr(x)?;
                let zero = self.b.ins().iconst(I64, 0);
                let (r, of) = self.b.ins().ssub_overflow(zero, v);
                self.trap_if(of, *trap);
                r
            }
            Kind::Arith(op, l, r, trap) => {
                let (l, r) = (self.expr(l)?, self.expr(r)?);
                let (v, of) = match op {
                    Arith::Add => self.b.ins().sadd_overflow(l, r),
                    Arith::Sub => self.b.ins().ssub_overflow(l, r),
                    Arith::Mul => self.b.ins().smul_overflow(l, r),
                };
                self.trap_if(of, *trap);
                v
            }
            Kind::Div { l, r, zero, overflow } => {
                let divisor = if let Kind::Const(i) = r.kind { Some(i) } else { None };
                let (l, r) = (self.expr(l)?, self.expr(r)?);
                if divisor.is_none_or(|d| d == 0) {
                    let is_zero = self.b.ins().icmp_imm_s(IntCC::Equal, r, 0);
                    self.trap_if(is_zero, *zero);
                }
                if divisor.is_none_or(|d| d == -1) {
                    let min = self.b.ins().icmp_imm_s(IntCC::Equal, l, i64::MIN);
                    let neg = self.b.ins().icmp_imm_s(IntCC::Equal, r, -1);
                    let both = self.b.ins().band(min, neg);
                    self.trap_if(both, *overflow);
                }
                self.b.ins().sdiv(l, r)
            }
            Kind::Cmp(op, l, r) => {
                let (l, r) = (self.expr(l)?, self.expr(r)?);
                let cc = match op {
                    Cmp::Eq => IntCC::Equal,
                    Cmp::Ne => IntCC::NotEqual,
                    Cmp::Lt => IntCC::SignedLessThan,
                    Cmp::Le => IntCC::SignedLessThanOrEqual,
                    Cmp::Gt => IntCC::SignedGreaterThan,
                    Cmp::Ge => IntCC::SignedGreaterThanOrEqual,
                };
                self.b.ins().icmp(cc, l, r)
            }
            Kind::And(l, r) => self.short_circuit(l, r, false)?,
            Kind::Or(l, r) => self.short_circuit(l, r, true)?,
            Kind::If(c, t, f) => {
                let c = self.expr(c)?;
                let (tb, fb) = (self.b.create_block(), self.b.create_block());
                self.b.ins().brif(c, tb, &[], fb, &[]);
                self.merge(e.ty, &[(tb, t), (fb, f)])?
            }
            Kind::Match { scrut, arms, default } => {
                let tag = self.expr(scrut)?;
                let mut bodies: Vec<(Block, &Expr)> = arms.iter().map(|(_, x)| (self.b.create_block(), x)).collect();
                let mut switch = Switch::new();
                for ((tag, _), (block, _)) in arms.iter().zip(&bodies) {
                    switch.set_entry(*tag as u128, *block);
                }
                let otherwise = match default {
                    Some(d) => {
                        bodies.push((self.b.create_block(), d));
                        bodies[bodies.len() - 1].0
                    }
                    // The checker proved the match exhaustive, so the fallback is never taken.
                    None => bodies[0].0,
                };
                switch.emit(&mut self.b, tag, otherwise);
                self.merge(e.ty, &bodies)?
            }
            Kind::Block(stmts, tail) => {
                for s in stmts {
                    match s {
                        Stmt::Let(id, x) => self.locals[*id] = self.expr(x)?,
                        Stmt::Expr(x) => {
                            self.expr(x)?;
                        }
                    }
                }
                self.expr(tail)?
            }
            Kind::Call { func, args, site, tail } => {
                let depth = if *tail { self.b.ins().iadd_imm_s(self.depth, -1) } else { self.depth };
                let mut vals = vec![self.ctx, depth];
                for a in args {
                    let v = self.expr(a)?;
                    vals.push(self.widen(a.ty, v));
                }
                let call = self.b.ins().call(self.callees[func], &vals);
                let [v, status] = *self.b.inst_results(call) else { unreachable!("two results") };
                let (cold, next) = (self.b.create_block(), self.b.create_block());
                self.b.ins().brif(status, cold, &[], next, &[]);
                self.b.switch_to_block(cold);
                self.b.set_cold_block(cold);
                let relay = *self.relay.get_or_insert_with(|| self.b.create_block());
                let site = self.b.ins().iconst(I64, self.me | *site as i64);
                self.b.ins().jump(relay, &[site.into()]);
                self.b.switch_to_block(next);
                self.narrow(e.ty, v)
            }
            Kind::Loop { args, site } => {
                let mut vals = vec![];
                for a in args {
                    vals.push(self.expr(a)?.into());
                }
                let site = self.b.ins().iconst(I64, self.me | *site as i64);
                let depth = self.b.ins().iadd_imm_s(self.depth, -1);
                vals.splice(0..0, [depth.into(), site.into()]);
                self.b.ins().jump(self.head, &vals);
                return Err(Diverged);
            }
            Kind::Assert(c, trap) => {
                let ok = self.expr(c)?;
                self.trap_unless(ok, *trap);
                self.b.ins().iconst(I8, 0)
            }
            Kind::Trap(trap) => {
                self.trap(*trap);
                return Err(Diverged);
            }
        })
    }

    /// `&&` and `||`: the right side runs only if the left is not `decided`.
    fn short_circuit(&mut self, l: &Expr, r: &Expr, decided: bool) -> E {
        let l = self.expr(l)?;
        let (rhs, done) = (self.b.create_block(), self.b.create_block());
        let out = self.b.append_block_param(done, I8);
        let known = self.b.ins().iconst(I8, decided as i64);
        if decided {
            self.b.ins().brif(l, done, &[known.into()], rhs, &[]);
        } else {
            self.b.ins().brif(l, rhs, &[], done, &[known.into()]);
        }
        self.b.switch_to_block(rhs);
        if let Ok(r) = self.expr(r) {
            self.b.ins().jump(done, &[r.into()]);
        }
        self.b.switch_to_block(done);
        Ok(out)
    }

    /// Generates each branch in its block and joins the ones that return.
    fn merge(&mut self, ty: Ty, branches: &[(Block, &Expr)]) -> E {
        let mut join = None;
        for (block, x) in branches {
            self.b.switch_to_block(*block);
            if let Ok(v) = self.expr(x) {
                let (done, _) = *join.get_or_insert_with(|| {
                    let done = self.b.create_block();
                    (done, self.b.append_block_param(done, clif(ty)))
                });
                self.b.ins().jump(done, &[v.into()]);
            }
        }
        let (done, out) = join.ok_or(Diverged)?;
        self.b.switch_to_block(done);
        Ok(out)
    }
}
