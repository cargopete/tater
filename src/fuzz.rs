//! `tato fuzz`: property-test every contract. For each pure `fn` with an `ensures`, inputs are generated from the
//! parameter types, the ones that meet `requires` are kept, and any call that breaks a contract or fails at run time is
//! shrunk and printed as a call in tato's own syntax. Assumes the program checked clean.
//!
//! A run is a function of the program, the seed and the run count: each fn draws from its own stream, seeded from the
//! seed and the fn's name, so `--fn NAME` repeats exactly what the full run did for that fn.

use crate::ast::*;
use crate::diag::Diag;
use crate::interp::{Interp, Value};
use std::collections::HashMap;

pub const DEFAULT_SEED: u64 = 1;
pub const DEFAULT_RUNS: usize = 100;
/// Inputs tried per wanted input that meets `requires`, before giving up on the function.
const ATTEMPTS_PER_RUN: usize = 10;
/// A function where fewer than one in this many wanted inputs met `requires` is reported as barely tested.
const BARELY_DIVISOR: usize = 10;
/// Calls one fuzzed call may make before it is given up on. A function that loops over an `Int` it is handed would
/// otherwise make one input cost seconds.
const FUEL: u64 = 20_000;
/// Evaluations the shrinker may spend on one failure.
const SHRINK_BUDGET: usize = 3000;

/// splitmix64: tiny, and the same on every platform.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// In `0..n`; `n` must be positive.
    pub fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

fn fn_seed(seed: u64, name: &str) -> u64 {
    // FNV-1a over the name, mixed with the seed.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    Rng::new(h ^ seed).next_u64()
}

const EDGES: &[i64] = &[
    0,
    1,
    -1,
    2,
    -2,
    10,
    100,
    255,
    256,
    1 << 31,
    -(1 << 31),
    (1 << 32) - 1,
    1 << 32,
    1 << 53,
    1 << 62,
    -(1 << 62),
    i64::MAX - 1,
    i64::MAX,
    i64::MIN + 1,
    i64::MIN,
];

const CHARS: &[char] = &['a', 'b', 'z', 'A', ' ', '0', '9', '-', '_', '.', '/', '"', '\\', '\n', 'é'];

/// Generates values from types.
pub struct Gen<'a> {
    types: HashMap<&'a str, &'a TypeDecl>,
    machines: HashMap<&'a str, &'a Machine>,
}

impl<'a> Gen<'a> {
    pub fn new(items: &'a [Item]) -> Gen<'a> {
        let mut g = Gen { types: HashMap::new(), machines: HashMap::new() };
        for it in items {
            match it {
                Item::Type(t) => {
                    g.types.insert(&t.name, t);
                }
                Item::Machine(m) => {
                    g.machines.insert(&m.name, m);
                }
                _ => {}
            }
        }
        g
    }

    fn int(&self, r: &mut Rng) -> i64 {
        match r.below(10) {
            0..=2 => EDGES[r.below(EDGES.len())],
            3..=5 => r.below(21) as i64 - 10,
            // Wide: a random number of random bits, either sign, so products and sums of two of them overflow.
            _ => {
                let bits = 1 + r.below(63) as u32;
                let v = (r.next_u64() >> (64 - bits)) as i64;
                if r.below(2) == 0 {
                    v
                } else {
                    -v
                }
            }
        }
    }

    /// `size` bounds lengths, `depth` bounds nesting.
    pub fn value(&self, t: &TypeExpr, r: &mut Rng, size: usize, depth: usize) -> Value {
        match t.name.as_str() {
            "Int" => Value::Int(self.int(r)),
            "Bool" => Value::Bool(r.below(2) == 0),
            "Text" => {
                let n = if r.below(5) == 0 { 0 } else { r.below(size + 1) };
                Value::Text((0..n).map(|_| CHARS[r.below(CHARS.len())]).collect())
            }
            "Unit" => Value::Unit,
            "List" => {
                let n = if depth == 0 { 0 } else { r.below(size + 1) };
                Value::List((0..n).map(|_| self.value(&t.args[0], r, size, depth - 1)).collect())
            }
            "Option" => {
                if depth == 0 || r.below(3) == 0 {
                    Value::Variant("None".into(), vec![])
                } else {
                    Value::Variant("Some".into(), vec![self.value(&t.args[0], r, size, depth - 1)])
                }
            }
            "Result" => {
                let (tag, i) = if r.below(2) == 0 { ("Ok", 0) } else { ("Err", 1) };
                Value::Variant(tag.into(), vec![self.value(&t.args[i], r, size, depth.saturating_sub(1))])
            }
            name => {
                if let Some(m) = self.machines.get(name) {
                    return Value::Variant(m.states[r.below(m.states.len())].0.clone(), vec![]);
                }
                match &self.types[name].body {
                    TypeBody::Record(fs) => {
                        let mut vs: Vec<(String, Value)> = fs.iter().map(|f| (f.name.clone(), self.value(&f.ty, r, size, depth.saturating_sub(1)))).collect();
                        vs.sort_by(|a, b| a.0.cmp(&b.0));
                        Value::Record(name.to_string(), vs)
                    }
                    TypeBody::Sum(vs) => {
                        let v = if depth == 0 {
                            // Out of depth: a variant that needs the fewest user types, so recursive types end.
                            let weight = |v: &Variant| v.fields.iter().filter(|f| self.is_user(f)).count();
                            let best = vs.iter().map(weight).min().unwrap();
                            let leaves: Vec<&Variant> = vs.iter().filter(|v| weight(v) == best).collect();
                            leaves[r.below(leaves.len())]
                        } else {
                            &vs[r.below(vs.len())]
                        };
                        Value::Variant(v.name.clone(), v.fields.iter().map(|f| self.value(f, r, size, depth.saturating_sub(1))).collect())
                    }
                }
            }
        }
    }

    fn is_user(&self, t: &TypeExpr) -> bool {
        self.types.contains_key(t.name.as_str()) || t.args.iter().any(|a| self.is_user(a))
    }

    /// Simpler values than `v`, simplest first.
    fn shrink(&self, t: &TypeExpr, v: &Value) -> Vec<Value> {
        let mut out = vec![];
        match (t.name.as_str(), v) {
            ("Int", Value::Int(i)) => {
                let i = *i;
                // Toward zero, then back toward `i` in halving steps, so the boundary of a failure is found.
                let mut cs = vec![0, 1, -1, i / 2];
                cs.extend((1..63).map(|k| i - i / (1i64 << k)));
                cs.push(i.saturating_sub(i.signum()));
                cs.push(i.checked_abs().unwrap_or(i64::MAX));
                for c in cs {
                    if c != i && c.unsigned_abs() <= i.unsigned_abs() && !out.contains(&Value::Int(c)) {
                        out.push(Value::Int(c));
                    }
                }
            }
            ("Bool", Value::Bool(true)) => out.push(Value::Bool(false)),
            ("Text", Value::Text(s)) => {
                let cs: Vec<char> = s.chars().collect();
                if !cs.is_empty() {
                    out.push(Value::Text(String::new()));
                    out.push(Value::Text(cs[..cs.len() / 2].iter().collect()));
                    for i in 0..cs.len().min(8) {
                        out.push(Value::Text(cs.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, c)| *c).collect()));
                    }
                    if cs.iter().any(|c| *c != 'a') {
                        out.push(Value::Text(cs.iter().map(|_| 'a').collect()));
                    }
                }
            }
            ("List", Value::List(xs)) => {
                if !xs.is_empty() {
                    out.push(Value::List(vec![]));
                    out.push(Value::List(xs[..xs.len() / 2].to_vec()));
                    for i in 0..xs.len().min(8) {
                        let mut ys = xs.clone();
                        ys.remove(i);
                        out.push(Value::List(ys));
                    }
                }
                for i in 0..xs.len().min(8) {
                    for c in self.shrink(&t.args[0], &xs[i]) {
                        let mut ys = xs.clone();
                        ys[i] = c;
                        out.push(Value::List(ys));
                    }
                }
            }
            ("Option", Value::Variant(n, a)) if n == "Some" => {
                out.push(Value::Variant("None".into(), vec![]));
                out.extend(self.shrink(&t.args[0], &a[0]).into_iter().map(|c| Value::Variant("Some".into(), vec![c])));
            }
            ("Result", Value::Variant(n, a)) => {
                let i = usize::from(n == "Err");
                out.extend(self.shrink(&t.args[i], &a[0]).into_iter().map(|c| Value::Variant(n.clone(), vec![c])));
            }
            (name, Value::Variant(n, _)) if self.machines.contains_key(name) => {
                let states = &self.machines[name].states;
                let at = states.iter().position(|s| s.0 == *n).unwrap_or(0);
                out.extend(states[..at].iter().map(|s| Value::Variant(s.0.clone(), vec![])));
            }
            (name, Value::Record(_, fs)) if self.types.contains_key(name) => {
                if let TypeBody::Record(decl) = &self.types[name].body {
                    for (i, (k, fv)) in fs.iter().enumerate() {
                        let Some(d) = decl.iter().find(|d| d.name == *k) else { continue };
                        for c in self.shrink(&d.ty, fv) {
                            let mut g = fs.clone();
                            g[i].1 = c;
                            out.push(Value::Record(name.to_string(), g));
                        }
                    }
                }
            }
            (name, Value::Variant(n, a)) if self.types.contains_key(name) => {
                if let TypeBody::Sum(vs) = &self.types[name].body {
                    let at = vs.iter().position(|x| x.name == *n).unwrap_or(0);
                    // An earlier variant that carries nothing is simpler.
                    out.extend(vs[..at].iter().filter(|x| x.fields.is_empty()).map(|x| Value::Variant(x.name.clone(), vec![])));
                    if let Some(v) = vs.get(at) {
                        for (i, ft) in v.fields.iter().enumerate() {
                            for c in self.shrink(ft, &a[i]) {
                                let mut b = a.clone();
                                b[i] = c;
                                out.push(Value::Variant(n.clone(), b));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        out
    }

    /// `v` as an expression in tato's syntax.
    pub fn show(&self, t: &TypeExpr, v: &Value) -> String {
        match (t.name.as_str(), v) {
            (_, Value::Int(i)) if *i == i64::MIN => "-9223372036854775807 - 1".to_string(),
            (_, Value::Int(i)) => i.to_string(),
            (_, Value::Text(s)) => {
                let mut o = String::from("\"");
                for c in s.chars() {
                    match c {
                        '"' => o.push_str("\\\""),
                        '\\' => o.push_str("\\\\"),
                        '\n' => o.push_str("\\n"),
                        '\t' => o.push_str("\\t"),
                        c => o.push(c),
                    }
                }
                o + "\""
            }
            (_, Value::List(xs)) => {
                let e = t.args.first();
                let parts: Vec<String> = xs.iter().map(|x| e.map(|e| self.show(e, x)).unwrap_or_else(|| x.debug())).collect();
                format!("[{}]", parts.join(", "))
            }
            ("Option", Value::Variant(n, a)) | ("Result", Value::Variant(n, a)) => {
                let i = usize::from(n == "Err");
                match a.first() {
                    None => n.clone(),
                    Some(x) => format!("{}({})", n, self.show(&t.args[i.min(t.args.len() - 1)], x)),
                }
            }
            (name, Value::Variant(n, _)) if self.machines.contains_key(name) => format!("{}.{}", name, n),
            (name, Value::Record(_, fs)) if self.types.contains_key(name) => {
                let TypeBody::Record(decl) = &self.types[name].body else { return v.debug() };
                let parts: Vec<String> =
                    decl.iter().filter_map(|d| fs.iter().find(|f| f.0 == d.name).map(|(k, x)| format!("{}: {}", k, self.show(&d.ty, x)))).collect();
                format!("{} {{ {} }}", name, parts.join(", "))
            }
            (name, Value::Variant(n, a)) if self.types.contains_key(name) => match &self.types[name].body {
                TypeBody::Sum(vs) => match vs.iter().find(|x| x.name == *n) {
                    Some(var) if !a.is_empty() => {
                        let parts: Vec<String> = var.fields.iter().zip(a).map(|(ft, x)| self.show(ft, x)).collect();
                        format!("{}({})", n, parts.join(", "))
                    }
                    _ => n.clone(),
                },
                _ => v.debug(),
            },
            _ => v.debug(),
        }
    }
}

/// What a fuzzed call did, as a stable key: the same key after shrinking means the same bug.
#[derive(Clone, PartialEq, Debug)]
struct Failure {
    code: &'static str,
    at: usize,
}

pub struct Found {
    /// The call, in tato's syntax, after shrinking.
    pub call: String,
    pub diag: Diag,
    pub shrunk_from: String,
}

pub struct FnReport {
    pub name: String,
    pub name_span: crate::diag::Span,
    /// Inputs generated.
    pub tried: usize,
    /// Of those, the ones that met every `requires`.
    pub met: usize,
    pub failure: Option<Found>,
    /// Inputs wanted; fewer than a tenth of it met `requires`.
    pub barely: bool,
    pub wanted: usize,
}

pub struct Options {
    pub seed: u64,
    pub runs: usize,
    pub only: Option<String>,
}

/// Functions that are fuzzed: an `ensures`, and no effect.
pub fn targets(items: &[Item]) -> impl Iterator<Item = &FnDecl> {
    items.iter().filter_map(|it| match it {
        Item::Fn(f) if !f.ensures.is_empty() && f.declared_effects().is_empty() => Some(f),
        _ => None,
    })
}

/// `None`: `requires` turned the input away. `Some(None)`: the call passed. `Some(Some(_))`: it failed.
fn attempt(it: &mut Interp, f: &FnDecl, args: &[Value]) -> Option<Option<(Failure, Diag)>> {
    it.output.clear();
    it.fuel = if f.params.is_empty() { None } else { Some(FUEL) };
    match it.requires_hold_here(&f.name, args) {
        Ok(true) => {}
        Ok(false) => return None,
        // `requires` itself failed to run (an overflow in the clause, say): the input is not one the fn accepts.
        Err(_) => return None,
    }
    Some(match it.call_named_here(&f.name, args.to_vec()) {
        Ok(_) => None,
        // Too slow to judge: not a failure, and not an input that was tested either.
        Err(d) if d.code == crate::interp::OUT_OF_FUEL => return None,
        Err(d) => Some((Failure { code: d.code, at: d.span.start }, d)),
    })
}

pub fn fuzz(src: &str, items: &[Item], opts: &Options) -> Vec<FnReport> {
    // One deep stack for the whole run: a thread per call would cost more than the calls.
    crate::interp::big_stack(|| fuzz_here(src, items, opts))
}

fn fuzz_here(src: &str, items: &[Item], opts: &Options) -> Vec<FnReport> {
    let gen = Gen::new(items);
    let mut it = Interp::new(src, items);
    let mut reports = vec![];
    for f in targets(items) {
        if opts.only.as_ref().is_some_and(|o| *o != f.name) {
            continue;
        }
        let mut rng = Rng::new(fn_seed(opts.seed, &f.name));
        let (mut tried, mut met) = (0, 0);
        let mut failure = None;
        // With no parameters there is one call to make.
        let wanted = if f.params.is_empty() { 1 } else { opts.runs };
        let max = wanted * ATTEMPTS_PER_RUN;
        while met < wanted && tried < max {
            // Small inputs first, larger as the run goes on.
            let size = 1 + (tried * 6 / max.max(1)).min(6);
            let depth = 2 + (tried * 3 / max.max(1)).min(3);
            let args: Vec<Value> = f.params.iter().map(|p| gen.value(&p.ty, &mut rng, size, depth)).collect();
            tried += 1;
            let Some(res) = attempt(&mut it, f, &args) else { continue };
            met += 1;
            if let Some((fail, _)) = res {
                failure = Some(shrink_found(&gen, &mut it, f, args, fail));
                break;
            }
        }
        let barely = failure.is_none() && met * BARELY_DIVISOR < wanted;
        reports.push(FnReport { name: f.name.clone(), name_span: f.name_span, tried, met, failure, barely, wanted });
    }
    reports
}

fn call_text(gen: &Gen, f: &FnDecl, args: &[Value]) -> String {
    let parts: Vec<String> = f.params.iter().zip(args).map(|(p, a)| gen.show(&p.ty, a)).collect();
    format!("{}({})", f.name, parts.join(", "))
}

fn shrink_found(gen: &Gen, it: &mut Interp, f: &FnDecl, args: Vec<Value>, fail: Failure) -> Found {
    let shrunk_from = call_text(gen, f, &args);
    let mut best = args;
    let mut budget = SHRINK_BUDGET;
    'again: loop {
        for i in 0..best.len() {
            for c in gen.shrink(&f.params[i].ty, &best[i]) {
                if budget == 0 {
                    break 'again;
                }
                budget -= 1;
                let mut cand = best.clone();
                cand[i] = c;
                if let Some(Some((got, _))) = attempt(it, f, &cand) {
                    if got == fail {
                        best = cand;
                        continue 'again;
                    }
                }
            }
        }
        break;
    }
    let diag = match attempt(it, f, &best) {
        Some(Some((_, d))) => d,
        _ => unreachable!("the shrunk input still fails"),
    };
    Found { call: call_text(gen, f, &best), diag, shrunk_from }
}
