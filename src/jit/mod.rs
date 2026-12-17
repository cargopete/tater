//! Cranelift JIT for the scalar subset of tato (`tato run --jit`).
//!
//! A function compiles if its signature and body stay within `Int`, `Bool`, `Unit` and payload-free enums, and
//! everything it calls compiles too. The rest stays on the interpreter, which hands over to native code at each
//! call it can. The interpreter is the reference: `tests/jit.rs` holds both engines to the same values and the
//! same diagnostics.

mod codegen;
mod ir;
mod lower;
pub mod simd;

use crate::ast::Item;
use crate::diag::{Diag, Span};
use crate::interp::{Native, Value};
use codegen::{Code, Compiler};
use cranelift_codegen::isa::OwnedTargetIsa;
use cranelift_codegen::settings::{self, Configurable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Module};
use ir::{TrapKind, Ty};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

type Entry = unsafe extern "C" fn(ctx: *mut i64, depth: i64, code: *const u8) -> i64;

#[derive(Clone, Copy)]
struct Compiled {
    code: *const u8,
    entry: Entry,
    size: usize,
}

// SAFETY: the code is never written again, and it is only called through a borrow of the `Jit` that owns it.
unsafe impl Send for Compiled {}
unsafe impl Sync for Compiled {}

/// A compiled function, callable from any thread without the interpreter.
#[derive(Clone, Copy)]
pub struct NativeFn<'j> {
    jit: &'j Jit,
    func: usize,
    compiled: Compiled,
}

impl NativeFn<'_> {
    /// Arguments and result are raw words: an `Int` as it is, a `Bool` as 0 or 1, an enum as its variant's position.
    /// There is no call in the source to point at, so diagnostics about the call point at the function's name.
    ///
    /// Runs on the caller's stack. Recursion to the limit takes under 1 MB for a small function, and up to 128 MB for
    /// the largest that compile.
    pub fn call(&self, args: &[i64]) -> Result<i64, Box<Diag>> {
        self.jit.enter(self.func, self.compiled, args, 0).map_err(|t| {
            let f = self.jit.program.funcs[self.func].1.as_ref().expect("compiled");
            Box::new(self.jit.diagnose(&t, f.traps[0].span))
        })
    }
}

/// Where the compile time went.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub lower: Duration,
    pub codegen: Duration,
    /// Copying code into executable memory and resolving calls.
    pub link: Duration,
    pub code_bytes: usize,
    pub threads: usize,
}

pub struct FnReport<'j> {
    pub name: &'j str,
    /// Code size in bytes, or where and why the function stays on the interpreter.
    pub native: Result<usize, (Span, &'j str)>,
}

pub struct Jit {
    program: ir::Program,
    index: HashMap<String, usize>,
    compiled: Vec<Option<Compiled>>,
    /// Owns the executable memory. `Some` until drop.
    module: Option<JITModule>,
    calls: AtomicU64,
    /// Fns that `list.par_map` can run as vector code, each compiled the first time it is needed.
    kernels: HashMap<String, (simd::Kernel, OnceLock<Option<Vector>>)>,
    pub stats: Stats,
}

/// A kernel in executable memory.
struct Vector {
    run: simd::KernelFn,
    module: Option<JITModule>,
}

// SAFETY: as for `Jit`: the code is never written again and the module is only touched on drop.
unsafe impl Send for Vector {}
unsafe impl Sync for Vector {}

impl Drop for Vector {
    fn drop(&mut self) {
        if let Some(m) = self.module.take() {
            // SAFETY: `run` is only reachable through a borrow of `self`.
            unsafe { m.free_memory() }
        }
    }
}

impl Vector {
    fn new(k: &simd::Kernel) -> Result<Vector, String> {
        let isa = host_isa()?;
        let (ctx, _) = simd::compile(&*isa, k)?;
        let code = ctx.compiled_code().expect("just compiled");
        let mut module = JITModule::new(JITBuilder::with_isa(isa, cranelift_module::default_libcall_names()));
        let id = module.declare_anonymous_function(&ctx.func.signature).map_err(|e| e.to_string())?;
        module.define_function_bytes(id, code.buffer.min_alignment as u64, code.code_buffer(), &[]).map_err(|e| e.to_string())?;
        module.finalize_definitions().map_err(|e| e.to_string())?;
        // SAFETY: the function was compiled with `simd::signature`, which is `KernelFn` in the host's C ABI.
        let run = unsafe { std::mem::transmute::<*const u8, simd::KernelFn>(module.get_finalized_function(id)) };
        Ok(Vector { run, module: Some(module) })
    }
}

// SAFETY: `module` is not `Sync`, but nothing touches it between `compile` and drop. Native code writes only to its own
// stack and to the context block of the call.
unsafe impl Sync for Jit {}

impl Drop for Jit {
    fn drop(&mut self) {
        if let Some(m) = self.module.take() {
            // SAFETY: every way to run the code borrows `self`.
            unsafe { m.free_memory() }
        }
    }
}

/// A trap, in the words native code left behind.
struct Trapped {
    trap: i64,
    site: i64,
    vals: [i64; lower::MAX_PARAMS + 1],
}

impl Jit {
    /// Compiles what it can. Fails only if this machine has no Cranelift backend or Cranelift itself fails.
    pub fn compile(src: &str, items: &[Item]) -> Result<Jit, String> {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        Jit::compile_on(src, items, threads)
    }

    /// As `compile`, on at most this many threads.
    pub fn compile_on(src: &str, items: &[Item], max_threads: usize) -> Result<Jit, String> {
        let t0 = Instant::now();
        let program = lower::lower(src, items, max_threads);
        let lowered = Instant::now();

        let isa = host_isa()?;
        let mut module = JITModule::new(JITBuilder::with_isa(isa.clone(), cranelift_module::default_libcall_names()));
        let arity = |i: usize| program.funcs[i].1.as_ref().map_or(0, |f: &ir::Func| f.params.len());
        let native: Vec<usize> = (0..program.funcs.len()).filter(|i| program.funcs[*i].1.is_ok()).collect();
        let mut ids: Vec<Option<FuncId>> = vec![None; program.funcs.len()];
        for &i in &native {
            ids[i] = Some(module.declare_anonymous_function(&codegen::signature(arity(i))).map_err(|e| e.to_string())?);
        }

        let threads = threads_for(native.len(), CODEGEN_MIN, max_threads);
        let chunks = split(&native, threads, |chunk: &[usize]| {
            let mut c = Compiler::new(&*isa);
            let one = |&i: &usize| Ok((ids[i].expect("declared above"), c.function(i, program.funcs[i].1.as_ref().expect("native"), &arity, &ids)?));
            chunk.iter().map(one).collect::<Result<Vec<_>, String>>()
        });
        let mut code = chunks.into_iter().collect::<Result<Vec<Vec<(FuncId, Code)>>, _>>()?;
        let mut entries: BTreeMap<usize, FuncId> = BTreeMap::new();
        let mut shared = Compiler::new(&*isa);
        for a in native.iter().map(|i| arity(*i)) {
            if let std::collections::btree_map::Entry::Vacant(slot) = entries.entry(a) {
                let id = *slot.insert(module.declare_anonymous_function(&codegen::entry_signature(&*isa)).map_err(|e| e.to_string())?);
                code.push(vec![(id, shared.entry(a, id)?)]);
            }
        }
        let generated = Instant::now();

        let mut sizes = HashMap::new();
        for (id, c) in code.iter().flatten() {
            module.define_function_bytes(*id, c.align, &c.bytes, &c.relocs).map_err(|e| e.to_string())?;
            sizes.insert(*id, c.bytes.len());
        }
        module.finalize_definitions().map_err(|e| e.to_string())?;
        let compiled = ids
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let id = (*id)?;
                // SAFETY: the entry was compiled with `entry_signature`, which is `Entry` in the host's C ABI.
                let entry = unsafe { std::mem::transmute::<*const u8, Entry>(module.get_finalized_function(entries[&arity(i)])) };
                Some(Compiled { code: module.get_finalized_function(id), entry, size: sizes[&id] })
            })
            .collect();

        let stats = Stats { lower: lowered - t0, codegen: generated - lowered, link: generated.elapsed(), code_bytes: sizes.values().sum(), threads };
        let index = program.funcs.iter().enumerate().map(|(i, (n, _))| (n.clone(), i)).collect();
        let kernels = items
            .iter()
            .filter_map(|it| match it {
                Item::Fn(f) => simd::kernel_of(f).map(|k| (f.name.clone(), (k, OnceLock::new()))),
                _ => None,
            })
            .collect();
        Ok(Jit { program, index, compiled, module: Some(module), calls: AtomicU64::new(0), kernels, stats })
    }

    /// Every function in the file, in source order.
    pub fn report(&self) -> Vec<FnReport<'_>> {
        let funcs = self.program.funcs.iter().zip(&self.compiled);
        funcs
            .map(|((name, f), c)| {
                let native = match f {
                    Ok(_) => Ok(c.map_or(0, |c| c.size)),
                    Err(u) => Err((u.span, u.why.as_str())),
                };
                FnReport { name, native }
            })
            .collect()
    }

    /// `name` as native code, if it compiled.
    pub fn function(&self, name: &str) -> Option<NativeFn<'_>> {
        let func = *self.index.get(name)?;
        Some(NativeFn { jit: self, func, compiled: self.compiled[func]? })
    }

    /// How many times the interpreter has handed over to native code.
    pub fn calls(&self) -> u64 {
        self.calls.load(Ordering::Relaxed)
    }

    fn enter(&self, func: usize, c: Compiled, args: &[i64], depth: usize) -> Result<i64, Box<Trapped>> {
        let arity = self.program.funcs[func].1.as_ref().map_or(0, |f| f.params.len());
        assert_eq!(args.len(), arity, "wrong number of arguments for native `{}`", self.program.funcs[func].0);
        let mut ctx = [0i64; codegen::CTX_WORDS];
        ctx[codegen::VALS..codegen::VALS + arity].copy_from_slice(args);
        // SAFETY: the code is alive as long as `self`, the arity matches, and `ctx` has every word it may touch.
        let status = unsafe { (c.entry)(ctx.as_mut_ptr(), depth as i64, c.code) };
        if status == 0 {
            return Ok(ctx[codegen::RET]);
        }
        let mut vals = [0; lower::MAX_PARAMS + 1];
        vals.copy_from_slice(&ctx[codegen::VALS..]);
        Err(Box::new(Trapped { trap: ctx[codegen::TRAP], site: ctx[codegen::SITE], vals }))
    }

    fn to_word(&self, t: Ty, v: &Value) -> i64 {
        match (t, v) {
            (Ty::Int, Value::Int(i)) => *i,
            (Ty::Bool, Value::Bool(b)) => *b as i64,
            (Ty::Unit, Value::Unit) => 0,
            (Ty::Enum(e), Value::Variant(n, _)) => self.program.enums[e].iter().position(|v| v == n).expect("the checker resolved this variant") as i64,
            _ => unreachable!("the checker rules out {:?} here", v),
        }
    }

    fn to_value(&self, t: Ty, w: i64) -> Value {
        match t {
            Ty::Int => Value::Int(w),
            Ty::Bool => Value::Bool(w != 0),
            Ty::Unit | Ty::Never => Value::Unit,
            Ty::Enum(e) => Value::Variant(self.program.enums[e][w as usize].clone(), vec![]),
        }
    }

    /// Builds the diagnostic the interpreter would have built at the same point.
    fn diagnose(&self, t: &Trapped, call_span: Span) -> Diag {
        let func = |id: i64| self.program.funcs[(id >> 32) as usize].1.as_ref().expect("only native code traps");
        let low = |id: i64| (id & 0xffff_ffff) as usize;
        let f = func(t.trap);
        let trap = &f.traps[low(t.trap)];
        let site = if t.site == codegen::PENDING { Some(call_span) } else { (t.site >= 0).then(|| func(t.site).sites[low(t.site)]) };
        let args = || {
            let shown: Vec<String> = f.params.iter().zip(&t.vals).map(|((n, ty), w)| format!("{} = {}", n, self.to_value(*ty, *w).debug())).collect();
            shown.join(", ")
        };
        match trap.kind {
            TrapKind::Plain => Diag::new(trap.code, trap.span, trap.msg.clone()),
            TrapKind::TooDeep => Diag::new(trap.code, site.unwrap_or(call_span), trap.msg.clone()),
            TrapKind::Requires => Diag::new(trap.code, trap.span, trap.msg.clone()).note(format!("called here with {}", args()), site.unwrap_or(call_span)),
            TrapKind::Ensures => {
                let result = self.to_value(f.ret, t.vals[f.params.len()]).debug();
                Diag::new(trap.code, trap.span, trap.msg.clone()).note(format!("called here with {}; result = {}", args(), result), site.unwrap_or(call_span))
            }
        }
    }
}

impl Native for Jit {
    fn call(&self, name: &str, args: &[Value], depth: usize, call_span: Span) -> Option<Result<Value, Diag>> {
        let func = *self.index.get(name)?;
        let c = self.compiled[func]?;
        let f = self.program.funcs[func].1.as_ref().ok()?;
        self.calls.fetch_add(1, Ordering::Relaxed);
        let words: Vec<i64> = f.params.iter().zip(args).map(|((_, t), v)| self.to_word(*t, v)).collect();
        Some(self.enter(func, c, &words, depth).map(|w| self.to_value(f.ret, w)).map_err(|t| self.diagnose(&t, call_span)))
    }

    fn map_ints(&self, name: &str, src: &[i64], dst: &mut [i64]) -> bool {
        let Some((k, vector)) = self.kernels.get(name) else { return false };
        let (Some(lo), Some(hi)) = (src.iter().min(), src.iter().max()) else { return true };
        if dst.len() != src.len() || !k.fits(*lo, *hi) {
            return false;
        }
        let Some(v) = vector.get_or_init(|| Vector::new(k).ok()) else { return false };
        // SAFETY: both slices have `src.len()` elements, and the kernel reads and writes no more than that.
        unsafe { (v.run)(src.as_ptr(), dst.as_mut_ptr(), src.len()) };
        true
    }
}

impl Jit {
    /// Whether `name` is a vector kernel: a fn of one `Int` that is `+`, `-`, `*` and negation of its parameter.
    pub fn is_kernel(&self, name: &str) -> bool {
        self.kernels.contains_key(name)
    }
}

/// Functions a thread needs to be worth starting. Measured: from eight functions on, two threads beat one.
const CODEGEN_MIN: usize = 4;

fn threads_for(n: usize, min: usize, max: usize) -> usize {
    max.min(n / min).max(1)
}

/// Runs `f` on consecutive parts of `items`, one per thread, and returns the results in order.
fn split<T: Sync, R: Send>(items: &[T], threads: usize, f: impl Fn(&[T]) -> R + Sync) -> Vec<R> {
    if threads == 1 {
        return vec![f(items)];
    }
    let f = &f;
    std::thread::scope(|s| {
        let start = |part| std::thread::Builder::new().stack_size(16 << 20).spawn_scoped(s, move || f(part)).expect("start compiler thread");
        let parts: Vec<_> = items.chunks(items.len().div_ceil(threads)).map(start).collect();
        parts.into_iter().map(|t| t.join().expect("compiler thread panicked")).collect()
    })
}

fn host_isa() -> Result<OwnedTargetIsa, String> {
    let builder = cranelift_native::builder().map_err(|e| format!("no native backend for this machine: {}", e))?;
    finish(builder)
}

/// The ISA for another machine, by the name Cranelift knows it by.
fn isa_for(triple: &str) -> Result<OwnedTargetIsa, String> {
    finish(cranelift_codegen::isa::lookup_by_name(triple).map_err(|e| format!("no backend for `{}`: {}", triple, e))?)
}

fn finish(builder: cranelift_codegen::isa::Builder) -> Result<OwnedTargetIsa, String> {
    let mut flags = settings::builder();
    for (k, v) in [
        // "speed" takes half as long again and makes none of `benches/programs` faster.
        ("opt_level", "none"),
        ("is_pic", "false"),
        ("use_colocated_libcalls", "false"),
        ("unwind_info", "false"),
        // A frame bigger than the guard page must not be able to step over it.
        ("enable_probestack", "true"),
        ("probestack_strategy", "inline"),
        ("enable_verifier", if cfg!(debug_assertions) { "true" } else { "false" }),
    ] {
        flags.set(k, v).map_err(|e| format!("cranelift flag `{}`: {}", k, e))?;
    }
    builder.finish(settings::Flags::new(flags)).map_err(|e| e.to_string())
}
