//! Cranelift JIT for the scalar subset of tato (`tato run --jit`).
//!
//! A function compiles if its signature and body stay within `Int`, `Bool`, `Unit` and payload-free enums, and
//! everything it calls compiles too. The rest stays on the interpreter, which hands over to native code at each
//! call it can. The interpreter is the reference: `tests/jit.rs` holds both engines to the same values and the
//! same diagnostics.

mod codegen;
mod ir;
mod lower;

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
    pub reused: usize,
}

pub struct FnReport<'j> {
    pub name: &'j str,
    /// Code size in bytes, or where and why the function stays on the interpreter.
    pub native: Result<usize, (Span, &'j str)>,
}

/// Relocatable machine code from the previous compilation. Executable memory is never retained.
#[derive(Default)]
pub struct Cache {
    layout: Vec<(String, Option<usize>)>,
    functions: HashMap<usize, (String, Code)>,
}

pub struct Jit {
    program: ir::Program,
    index: HashMap<String, usize>,
    compiled: Vec<Option<Compiled>>,
    /// Owns the executable memory. `Some` until drop.
    module: Option<JITModule>,
    calls: AtomicU64,
    pub stats: Stats,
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
        Self::compile_cached_on(src, items, max_threads, &mut Cache::default())
    }

    pub fn compile_cached(src: &str, items: &[Item], cache: &mut Cache) -> Result<Jit, String> {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        Self::compile_cached_on(src, items, threads, cache)
    }

    fn compile_cached_on(src: &str, items: &[Item], max_threads: usize, cache: &mut Cache) -> Result<Jit, String> {
        let t0 = Instant::now();
        let program = lower::lower(src, items, max_threads);
        let layout: Vec<_> = program.funcs.iter().map(|(name, f)| (name.clone(), f.as_ref().ok().map(|f| f.params.len()))).collect();
        // Relocations refer to declaration indices; a changed layout invalidates every cached object.
        if cache.layout != layout {
            cache.functions.clear();
            cache.layout = layout;
        }
        let lowered = Instant::now();

        let isa = host_isa()?;
        let mut module = JITModule::new(JITBuilder::with_isa(isa.clone(), cranelift_module::default_libcall_names()));
        let arity = |i: usize| program.funcs[i].1.as_ref().map_or(0, |f: &ir::Func| f.params.len());
        let native: Vec<usize> = (0..program.funcs.len()).filter(|i| program.funcs[*i].1.is_ok()).collect();
        let mut ids: Vec<Option<FuncId>> = vec![None; program.funcs.len()];
        for &i in &native {
            ids[i] = Some(module.declare_anonymous_function(&codegen::signature(arity(i))).map_err(|e| e.to_string())?);
        }

        let keys: HashMap<usize, String> = native
            .iter()
            .map(|&i| {
                let mut f = program.funcs[i].1.as_ref().expect("native").clone();
                // Source offsets belong to the current diagnostic table, not to the emitted instructions.
                for trap in &mut f.traps {
                    trap.span = Span::default();
                }
                for site in &mut f.sites {
                    *site = Span::default();
                }
                (i, format!("{:?}", f))
            })
            .collect();
        let changed: Vec<_> = native.iter().copied().filter(|i| cache.functions.get(i).is_none_or(|(key, _)| key != &keys[i])).collect();
        let reused = native.len() - changed.len();
        let threads = threads_for(changed.len(), CODEGEN_MIN, max_threads);
        let chunks = split(&changed, threads, |chunk: &[usize]| {
            let mut c = Compiler::new(&*isa);
            let one = |&i: &usize| Ok((i, c.function(i, program.funcs[i].1.as_ref().expect("native"), &arity, &ids)?));
            chunk.iter().map(one).collect::<Result<Vec<_>, String>>()
        });
        for chunk in chunks {
            for (i, code) in chunk? {
                cache.functions.insert(i, (keys[&i].clone(), code));
            }
        }
        let mut code: Vec<Vec<(FuncId, Code)>> = vec![native.iter().map(|i| (ids[*i].expect("declared above"), cache.functions[i].1.clone())).collect()];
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

        let stats = Stats { lower: lowered - t0, codegen: generated - lowered, link: generated.elapsed(), code_bytes: sizes.values().sum(), threads, reused };
        let index = program.funcs.iter().enumerate().map(|(i, (n, _))| (n.clone(), i)).collect();
        Ok(Jit { program, index, compiled, module: Some(module), calls: AtomicU64::new(0), stats })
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
    let builder = cranelift_native::builder().map_err(|e| format!("no native backend for this machine: {}", e))?;
    builder.finish(settings::Flags::new(flags)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    fn compile(src: &str, cache: &mut Cache) -> Jit {
        let (items, diags) = crate::check_source(src);
        assert!(diags.is_empty(), "{diags:?}");
        Jit::compile_cached(src, &items.unwrap(), cache).unwrap()
    }

    #[test]
    fn edits_relink_unchanged_callers_and_refresh_spans() {
        let mut cache = Cache::default();
        let first = "fn value() -> Int { 1 } fn main() -> Int { value() }";
        let jit = compile(first, &mut cache);
        assert_eq!(jit.stats.reused, 0);
        assert_eq!(jit.function("main").unwrap().call(&[]).unwrap(), 1);
        let second = "fn value() -> Int { 22 } fn main() -> Int { value() }";
        let jit = compile(second, &mut cache);
        assert_eq!(jit.stats.reused, 1);
        assert_eq!(jit.function("main").unwrap().call(&[]).unwrap(), 22);
        let jit = compile(second, &mut cache);
        assert_eq!(jit.stats.reused, 2);
    }

    #[test]
    fn cached_traps_use_current_source_offsets() {
        let mut cache = Cache::default();
        let source = "fn divide(x: Int) -> Int { 10 / x }";
        let first = compile(source, &mut cache);
        let old = first.function("divide").unwrap().call(&[0]).unwrap_err();
        let shifted = format!("\n\n{source}");
        let second = compile(&shifted, &mut cache);
        assert_eq!(second.stats.reused, 1);
        let new = second.function("divide").unwrap().call(&[0]).unwrap_err();
        assert_eq!(new.span.start, old.span.start + 2);
    }

    #[test]
    fn declaration_reordering_invalidates_relocations() {
        let mut cache = Cache::default();
        compile("fn value() -> Int { 1 } fn main() -> Int { value() }", &mut cache);
        let jit = compile("fn main() -> Int { value() } fn value() -> Int { 2 }", &mut cache);
        assert_eq!(jit.stats.reused, 0);
        assert_eq!(jit.function("main").unwrap().call(&[]).unwrap(), 2);
    }
}
