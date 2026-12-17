//! Vector kernels for `list.par_map`.
//!
//! A fn of one `Int` parameter whose body is `+`, `-`, `*` and negation over the parameter and integer literals is a
//! *kernel*. It compiles to a loop that does four elements per round in two 128-bit lanes pairs (`i64x2`, which is SSE on
//! x86-64 and NEON on aarch64), and a scalar loop for what is left over.
//!
//! The interpreter stops on overflow, and vector adds wrap. So a kernel is only run on a chunk whose range, pushed through
//! the expression with interval arithmetic, cannot leave `Int`. Otherwise the chunk goes to the scalar path, which
//! reports the overflow exactly as the interpreter does.

use crate::ast::{BinOp, Expr, ExprKind, FnDecl, UnOp};
use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::types::{I64, I64X2};
use cranelift_codegen::ir::{AbiParam, InstBuilder, MemFlagsData, Signature, UserFuncName, Value};
use cranelift_codegen::isa::{CallConv, TargetIsa};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kernel {
    /// The parameter.
    X,
    Const(i64),
    Neg(Box<Kernel>),
    Add(Box<Kernel>, Box<Kernel>),
    Sub(Box<Kernel>, Box<Kernel>),
    Mul(Box<Kernel>, Box<Kernel>),
}

/// The kernel of `f`, if it is one. Contracts are not part of a kernel, so a fn that has any is not one.
pub fn kernel_of(f: &FnDecl) -> Option<Kernel> {
    let ([p], true, true, "Int") = (f.params.as_slice(), f.requires.is_empty(), f.ensures.is_empty(), f.ret.name.as_str()) else { return None };
    if p.ty.name != "Int" || f.uses.as_ref().is_some_and(|u| !u.effects.is_empty()) {
        return None;
    }
    build(&f.body, &p.name)
}

fn build(e: &Expr, x: &str) -> Option<Kernel> {
    Some(match &e.kind {
        ExprKind::Int(i) => Kernel::Const(*i),
        ExprKind::Var(n) if n == x => Kernel::X,
        ExprKind::Block(stmts, tail) if stmts.is_empty() => build(tail, x)?,
        ExprKind::Unary(UnOp::Neg, a) => Kernel::Neg(Box::new(build(a, x)?)),
        ExprKind::Binary(op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), a, b) => {
            let (a, b) = (Box::new(build(a, x)?), Box::new(build(b, x)?));
            match op {
                BinOp::Add => Kernel::Add(a, b),
                BinOp::Sub => Kernel::Sub(a, b),
                _ => Kernel::Mul(a, b),
            }
        }
        _ => return None,
    })
}

impl Kernel {
    /// Wrapping value, for the scalar tail and for tests.
    pub fn eval(&self, x: i64) -> i64 {
        match self {
            Kernel::X => x,
            Kernel::Const(c) => *c,
            Kernel::Neg(a) => a.eval(x).wrapping_neg(),
            Kernel::Add(a, b) => a.eval(x).wrapping_add(b.eval(x)),
            Kernel::Sub(a, b) => a.eval(x).wrapping_sub(b.eval(x)),
            Kernel::Mul(a, b) => a.eval(x).wrapping_mul(b.eval(x)),
        }
    }

    /// Whether every step stays in `Int` for every `x` in `lo..=hi`.
    pub fn fits(&self, lo: i64, hi: i64) -> bool {
        self.range(lo as i128, hi as i128).is_some()
    }

    fn range(&self, lo: i128, hi: i128) -> Option<(i128, i128)> {
        let r = match self {
            Kernel::X => (lo, hi),
            Kernel::Const(c) => (*c as i128, *c as i128),
            Kernel::Neg(a) => {
                let (l, h) = a.range(lo, hi)?;
                (-h, -l)
            }
            Kernel::Add(a, b) | Kernel::Sub(a, b) | Kernel::Mul(a, b) => {
                let ((al, ah), (bl, bh)) = (a.range(lo, hi)?, b.range(lo, hi)?);
                match self {
                    Kernel::Add(..) => (al + bl, ah + bh),
                    Kernel::Sub(..) => (al - bh, ah - bl),
                    _ => {
                        let p = [al * bl, al * bh, ah * bl, ah * bh];
                        (*p.iter().min().unwrap(), *p.iter().max().unwrap())
                    }
                }
            }
        };
        (r.0 >= i64::MIN as i128 && r.1 <= i64::MAX as i128).then_some(r)
    }
}

/// `extern "C" fn(src: *const i64, dst: *mut i64, n: usize)`.
pub type KernelFn = unsafe extern "C" fn(*const i64, *mut i64, usize);

fn signature(isa: &dyn TargetIsa) -> Signature {
    let mut s = Signature::new(CallConv::triple_default(isa.triple()));
    s.params = vec![AbiParam::new(I64); 3];
    s
}

/// Computes `k` on `x`, which is either an `i64x2` or an `i64`.
fn gen(b: &mut FunctionBuilder, k: &Kernel, x: Value, vector: bool) -> Value {
    match k {
        Kernel::X => x,
        Kernel::Const(c) => {
            let c = b.ins().iconst(I64, *c);
            if vector {
                b.ins().splat(I64X2, c)
            } else {
                c
            }
        }
        Kernel::Neg(a) => {
            let a = gen(b, a, x, vector);
            b.ins().ineg(a)
        }
        Kernel::Add(l, r) | Kernel::Sub(l, r) | Kernel::Mul(l, r) => {
            let (l2, r2) = (gen(b, l, x, vector), gen(b, r, x, vector));
            match k {
                Kernel::Add(..) => b.ins().iadd(l2, r2),
                Kernel::Sub(..) => b.ins().isub(l2, r2),
                _ => b.ins().imul(l2, r2),
            }
        }
    }
}

/// Compiles `k` for `isa`. Returns the context holding the code, and its VCode listing: the machine instructions, with
/// registers, before they are encoded.
pub fn compile(isa: &dyn TargetIsa, k: &Kernel) -> Result<(Context, String), String> {
    let mut ctx = Context::new();
    ctx.func.signature = signature(isa);
    ctx.func.name = UserFuncName::user(0, 0);
    let mut fbc = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
    let (entry, vhead, vbody, shead, sbody, exit) =
        (b.create_block(), b.create_block(), b.create_block(), b.create_block(), b.create_block(), b.create_block());
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let [src, dst, n] = *b.block_params(entry) else { unreachable!("three parameters") };
    let zero = b.ins().iconst(I64, 0);
    let vec_n = b.ins().band_imm_s(n, !3);
    b.ins().jump(vhead, &[zero.into()]);

    // Four elements a round: two vectors, so that the second multiply can start before the first has finished.
    let vi = b.append_block_param(vhead, I64);
    b.switch_to_block(vhead);
    let more = b.ins().icmp(IntCC::UnsignedLessThan, vi, vec_n);
    b.ins().brif(more, vbody, &[], shead, &[vi.into()]);

    b.switch_to_block(vbody);
    let mem = MemFlagsData::new().with_notrap();
    let off = b.ins().ishl_imm_s(vi, 3);
    let (from, to) = (b.ins().iadd(src, off), b.ins().iadd(dst, off));
    for lane in [0, 16] {
        let x = b.ins().load(I64X2, mem, from, lane);
        let y = gen(&mut b, k, x, true);
        b.ins().store(mem, y, to, lane);
    }
    let next = b.ins().iadd_imm_s(vi, 4);
    b.ins().jump(vhead, &[next.into()]);

    let si = b.append_block_param(shead, I64);
    b.switch_to_block(shead);
    let more = b.ins().icmp(IntCC::UnsignedLessThan, si, n);
    b.ins().brif(more, sbody, &[], exit, &[]);

    b.switch_to_block(sbody);
    let off = b.ins().ishl_imm_s(si, 3);
    let (from, to) = (b.ins().iadd(src, off), b.ins().iadd(dst, off));
    let x = b.ins().load(I64, mem, from, 0);
    let y = gen(&mut b, k, x, false);
    b.ins().store(mem, y, to, 0);
    let next = b.ins().iadd_imm_s(si, 1);
    b.ins().jump(shead, &[next.into()]);

    b.switch_to_block(exit);
    b.ins().return_(&[]);
    b.seal_all_blocks();
    b.finalize(isa.frontend_config());

    ctx.set_disasm(true);
    ctx.compile(isa, &mut ControlPlane::default()).map_err(|e| format!("{:?}", e))?;
    let vcode = ctx.compiled_code().and_then(|c| c.vcode.clone()).unwrap_or_default();
    Ok((ctx, vcode))
}

/// The VCode of `f` as a kernel for the target named by `triple`, e.g. `x86_64` or `aarch64`, or `None` if it is not one.
/// This does not need the machine to be of that kind.
pub fn listing(triple: &str, f: &FnDecl) -> Option<Result<String, String>> {
    let k = kernel_of(f)?;
    Some(super::isa_for(triple).and_then(|isa| compile(&*isa, &k)).map(|(_, v)| v))
}
