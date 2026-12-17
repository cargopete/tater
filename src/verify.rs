//! `verify` blocks: property tests whose inputs are generated from the parameter types, and the gate that lets a
//! result through only once they pass.
//!
//! ```text
//! verify "abs is never negative" (x: Int) requires x > -1000 { abs(x) >= 0 }
//! ```
//!
//! Inputs come from a seeded generator, so a run is the same every time. The first failure is shrunk to a smaller
//! counterexample, which is what `E0409` reports. `gate` feeds that report back to whatever produced the program and
//! asks again, up to a bound. `rank` orders candidate programs by how much of this they pass.

use crate::ast::*;
use crate::diag::{Diag, Span};
use crate::interp::{big_stack, Case, Interp, Native, Value};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct Options {
    /// Inputs that must pass the `requires` clauses and the property, per block.
    pub cases: usize,
    pub seed: u64,
    /// Candidates tried while making a counterexample smaller.
    pub max_shrinks: usize,
}

impl Default for Options {
    fn default() -> Options {
        Options { cases: 100, seed: 0x7a70, max_shrinks: 500 }
    }
}

#[derive(Clone, Debug)]
pub enum Status {
    Passed {
        cases: usize,
        discarded: usize,
    },
    Failed {
        /// The smallest input found, in parameter order.
        args: Vec<(String, Value)>,
        /// Why evaluating it failed, when the property did not simply come out false.
        cause: Option<Diag>,
        /// Inputs that passed before this one.
        passed: usize,
        shrinks: usize,
    },
    /// Too few inputs got past the `requires` clauses.
    GaveUp {
        passed: usize,
        discarded: usize,
    },
}

#[derive(Clone, Debug)]
pub struct Outcome {
    pub name: String,
    pub span: Span,
    pub status: Status,
}

impl Outcome {
    pub fn passed(&self) -> bool {
        matches!(self.status, Status::Passed { .. })
    }

    /// The typed error a failing block hands back: `E0409` with the counterexample, or `E0410`.
    pub fn diag(&self) -> Option<Diag> {
        match &self.status {
            Status::Passed { .. } => None,
            Status::Failed { args, cause, passed, shrinks } => {
                let shown: Vec<String> = args.iter().map(|(k, v)| format!("{} = {}", k, v.debug())).collect();
                let shown = if shown.is_empty() { "no inputs".to_string() } else { shown.join(", ") };
                let msg = format!("verify \"{}\" failed after {} passing input(s); counterexample: {}", self.name, passed, shown);
                let mut d = Diag::new("E0409", self.span, msg);
                if let Some(c) = cause {
                    d = d.note(format!("evaluating the property failed with {}: {}", c.code, c.message), c.span);
                }
                if *shrinks > 0 {
                    d = d.note(format!("shrunk in {} step(s) from the first input that failed", shrinks), self.span);
                }
                Some(d)
            }
            Status::GaveUp { passed, discarded } => {
                let msg = format!("verify \"{}\" gave up: {} input(s) passed and {} were rejected by `requires`", self.name, passed, discarded);
                Some(Diag::new("E0410", self.span, msg))
            }
        }
    }
}

/// Runs every `verify` block. Assumes the program checked clean.
pub fn run(src: &str, items: &[Item], opts: &Options, native: Option<&dyn Native>) -> Vec<Outcome> {
    let mut out = vec![];
    for it in items {
        if let Item::Verify(v) = it {
            let status = big_stack(|| {
                let mut interp = Interp::new(src, items);
                interp.native = native;
                run_one(&mut interp, items, v, opts)
            });
            out.push(Outcome { name: v.name.clone(), span: v.span, status });
        }
    }
    out
}

fn run_one(interp: &mut Interp, items: &[Item], v: &Verify, opts: &Options) -> Status {
    let mut g = Gen::new(items, opts.seed ^ fnv(&v.name));
    // Nothing to generate: the one input is the empty one.
    let wanted = if v.params.is_empty() { 1 } else { opts.cases.max(1) };
    let (mut passed, mut discarded) = (0, 0);
    let mut attempts = 0;
    while passed < wanted && attempts < wanted * 20 {
        let size = 1 + attempts * 40 / wanted;
        attempts += 1;
        let args: Vec<Value> = v.params.iter().map(|p| g.value(&p.ty, size, 0, &mut vec![])).collect();
        match interp.verify_case(v, &args) {
            Case::Pass => passed += 1,
            Case::Discard => discarded += 1,
            Case::Fail(cause) => return shrink(interp, &g, v, args, cause, passed, opts),
        }
    }
    if passed < wanted {
        Status::GaveUp { passed, discarded }
    } else {
        Status::Passed { cases: passed, discarded }
    }
}

/// Greedy: take the first simpler input that still fails, and start over from it.
fn shrink(interp: &mut Interp, g: &Gen, v: &Verify, mut args: Vec<Value>, mut cause: Option<Diag>, passed: usize, opts: &Options) -> Status {
    let (mut tried, mut steps) = (0, 0);
    'again: while tried < opts.max_shrinks {
        for i in 0..args.len() {
            for cand in g.shrinks(&args[i], &v.params[i].ty) {
                tried += 1;
                let mut next = args.clone();
                next[i] = cand;
                if let Case::Fail(c) = interp.verify_case(v, &next) {
                    args = next;
                    cause = c;
                    steps += 1;
                    continue 'again;
                }
                if tried >= opts.max_shrinks {
                    break 'again;
                }
            }
        }
        break;
    }
    Status::Failed { args: v.params.iter().map(|p| p.name.clone()).zip(args).collect(), cause, passed, shrinks: steps }
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// SplitMix64: small, and the same on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// Makes values of the program's types. Ints stay within `size` of zero, so arithmetic in a property only overflows if
/// the property itself does something wild.
struct Gen<'a> {
    decls: HashMap<&'a str, &'a TypeDecl>,
    machines: HashMap<&'a str, &'a Machine>,
    rng: Rng,
}

/// How deep a recursive type is unfolded before it has to end.
const DEPTH: usize = 6;

impl<'a> Gen<'a> {
    fn new(items: &'a [Item], seed: u64) -> Gen<'a> {
        let mut g = Gen { decls: HashMap::new(), machines: HashMap::new(), rng: Rng(seed) };
        for it in items {
            match it {
                Item::Type(t) => {
                    g.decls.insert(t.name.as_str(), t);
                }
                Item::Machine(m) => {
                    g.machines.insert(m.name.as_str(), m);
                }
                _ => {}
            }
        }
        g
    }

    fn value(&mut self, t: &TypeExpr, size: usize, depth: usize, stack: &mut Vec<String>) -> Value {
        let small = |g: &mut Gen, n: usize| g.rng.below(n + 1);
        match t.name.as_str() {
            "Int" => {
                if self.rng.below(8) == 0 {
                    return Value::Int([0, 1, -1, 2][self.rng.below(4)]);
                }
                let n = size as i64;
                Value::Int(self.rng.below(2 * size + 1) as i64 - n)
            }
            "Bool" => Value::Bool(self.rng.below(2) == 1),
            "Unit" => Value::Unit,
            "Text" => {
                let len = small(self, (size / 4).min(12));
                const A: &[u8] = b"abcxyz 019";
                Value::Text((0..len).map(|_| A[self.rng.below(A.len())] as char).collect())
            }
            "List" => {
                let len = if depth >= DEPTH { 0 } else { small(self, (size / 4).min(8)) };
                Value::List((0..len).map(|_| self.value(&t.args[0], size, depth + 1, stack)).collect())
            }
            "Option" => {
                if depth >= DEPTH || self.rng.below(4) == 0 {
                    Value::Variant("None".into(), vec![])
                } else {
                    Value::Variant("Some".into(), vec![self.value(&t.args[0], size, depth + 1, stack)])
                }
            }
            "Result" => {
                let (n, i) = if self.rng.below(2) == 0 { ("Ok", 0) } else { ("Err", 1) };
                Value::Variant(n.into(), vec![self.value(&t.args[i], size, depth + 1, stack)])
            }
            name => {
                if let Some(m) = self.machines.get(name) {
                    return Value::Variant(m.states[self.rng.below(m.states.len())].0.clone(), vec![]);
                }
                let Some(decl) = self.decls.get(name).copied() else { return Value::Unit };
                match &decl.body {
                    TypeBody::Record(fields) => {
                        stack.push(name.to_string());
                        let mut vs: Vec<(String, Value)> = fields.iter().map(|f| (f.name.clone(), self.value(&f.ty, size, depth + 1, stack))).collect();
                        stack.pop();
                        vs.sort_by(|a, b| a.0.cmp(&b.0));
                        Value::Record(name.to_string(), vs)
                    }
                    TypeBody::Sum(variants) => {
                        // Past the depth, only variants that do not contain the type again, or it never ends.
                        let ends = |v: &&Variant| v.fields.iter().all(|f| !stack.contains(&f.name) && f.name != name);
                        let pool: Vec<&Variant> = if depth >= DEPTH { variants.iter().filter(ends).collect() } else { variants.iter().collect() };
                        let pool = if pool.is_empty() { variants.iter().collect() } else { pool };
                        let v = pool[self.rng.below(pool.len())];
                        stack.push(name.to_string());
                        let args = if depth > DEPTH * 4 { vec![] } else { v.fields.iter().map(|f| self.value(f, size, depth + 1, stack)).collect() };
                        stack.pop();
                        Value::Variant(v.name.clone(), args)
                    }
                }
            }
        }
    }

    /// Simpler values of the same type, simplest first.
    fn shrinks(&self, v: &Value, t: &TypeExpr) -> Vec<Value> {
        let mut out = vec![];
        match v {
            Value::Int(n) => {
                for c in [0, n / 2, n - n.signum()] {
                    if c != *n && !out.contains(&Value::Int(c)) {
                        out.push(Value::Int(c));
                    }
                }
            }
            Value::Bool(true) => out.push(Value::Bool(false)),
            Value::Text(s) => {
                let cs: Vec<char> = s.chars().collect();
                if !cs.is_empty() {
                    out.push(Value::Text(String::new()));
                    out.push(Value::Text(cs[..cs.len() / 2].iter().collect()));
                    out.push(Value::Text(cs[1..].iter().collect()));
                    out.push(Value::Text(cs[..cs.len() - 1].iter().collect()));
                }
            }
            Value::List(xs) => {
                if !xs.is_empty() {
                    out.push(Value::List(vec![]));
                }
                for i in 0..xs.len() {
                    let mut ys = xs.clone();
                    ys.remove(i);
                    out.push(Value::List(ys));
                }
                for (i, x) in xs.iter().enumerate() {
                    for c in self.shrinks(x, &t.args[0]) {
                        let mut ys = xs.clone();
                        ys[i] = c;
                        out.push(Value::List(ys));
                    }
                }
            }
            Value::Record(n, fs) => {
                if let Some(TypeBody::Record(decl)) = self.decls.get(n.as_str()).map(|d| &d.body) {
                    for (i, (k, x)) in fs.iter().enumerate() {
                        if let Some(f) = decl.iter().find(|f| f.name == *k) {
                            for c in self.shrinks(x, &f.ty) {
                                let mut gs = fs.clone();
                                gs[i].1 = c;
                                out.push(Value::Record(n.clone(), gs));
                            }
                        }
                    }
                }
            }
            Value::Variant(n, args) => {
                let types: Vec<&TypeExpr> = match (t.name.as_str(), n.as_str()) {
                    ("Option", "Some") => {
                        out.push(Value::Variant("None".into(), vec![]));
                        vec![&t.args[0]]
                    }
                    ("Result", "Ok") => vec![&t.args[0]],
                    ("Result", _) => vec![&t.args[1]],
                    (ty, _) => match self.decls.get(ty).map(|d| &d.body) {
                        Some(TypeBody::Sum(vs)) => {
                            // An earlier variant is simpler, when it needs nothing.
                            if let Some(first) = vs.iter().find(|x| x.fields.is_empty()).filter(|x| x.name != *n) {
                                out.push(Value::Variant(first.name.clone(), vec![]));
                            }
                            vs.iter().find(|x| x.name == *n).map(|x| x.fields.iter().collect()).unwrap_or_default()
                        }
                        _ => vec![],
                    },
                };
                for (i, (x, ft)) in args.iter().zip(types).enumerate() {
                    for c in self.shrinks(x, ft) {
                        let mut bs = args.clone();
                        bs[i] = c;
                        out.push(Value::Variant(n.clone(), bs));
                    }
                }
            }
            _ => {}
        }
        out
    }
}

/// Everything standing between a program and being accepted.
pub struct Proof {
    /// Check errors, or else failed `test`s and `verify`s, each a typed diagnostic to feed back.
    pub diags: Vec<Diag>,
    pub tests: usize,
    pub verified: usize,
}

impl Proof {
    pub fn ok(&self) -> bool {
        self.diags.is_empty()
    }
}

/// Checks `src`, and if it is clean runs its `test` and `verify` blocks. This is "proven to work" for a tot's output:
/// a program with no `verify` blocks is held only to its `test`s and contracts.
pub fn prove(src: &str, opts: &Options) -> Proof {
    let (items, mut diags) = crate::check_source(src);
    let Some(items) = items.filter(|_| diags.is_empty()) else { return Proof { diags, tests: 0, verified: 0 } };
    let tests = crate::run_tests(src, &items);
    diags.extend(tests.iter().filter_map(|t| t.result.clone().err()));
    let outcomes = run(src, &items, opts, None);
    diags.extend(outcomes.iter().filter_map(|o| o.diag()));
    Proof { diags, tests: tests.len(), verified: outcomes.iter().filter(|o| o.passed()).count() }
}

pub enum Gate<T> {
    Accepted {
        value: T,
        attempts: usize,
    },
    /// Every attempt in the bound failed; `feedback` is why the last one did.
    Rejected {
        last: T,
        attempts: usize,
        feedback: Vec<Diag>,
    },
}

/// Asks `produce` for a result, up to `bound` times in all. It is given the attempt number (from 1) and the
/// diagnostics that sank the last attempt, none the first time, and the result is returned only once `prove` has
/// nothing to say about it.
pub fn gate<T>(bound: usize, mut produce: impl FnMut(usize, &[Diag]) -> T, mut prove: impl FnMut(&T) -> Vec<Diag>) -> Gate<T> {
    let mut feedback: Vec<Diag> = vec![];
    let mut attempt = 0;
    loop {
        attempt += 1;
        let value = produce(attempt, &feedback);
        feedback = prove(&value);
        if feedback.is_empty() {
            return Gate::Accepted { value, attempts: attempt };
        }
        if attempt >= bound.max(1) {
            return Gate::Rejected { last: value, attempts: attempt, feedback };
        }
    }
}

/// How one candidate program fared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ranked {
    /// Position in the list given to `rank`.
    pub index: usize,
    pub errors: usize,
    pub failed: usize,
    pub verified: usize,
}

/// Candidates best first, for `arena` to keep the first of: fewest errors, then fewest failed `test` or `verify`
/// blocks, then most `verify` blocks passed, then the earlier one.
pub fn rank(candidates: &[String], opts: &Options) -> Vec<Ranked> {
    let mut out: Vec<Ranked> = candidates
        .iter()
        .enumerate()
        .map(|(index, src)| {
            let (items, errs) = crate::check_source(src);
            if items.is_none() || !errs.is_empty() {
                return Ranked { index, errors: errs.len().max(1), failed: 0, verified: 0 };
            }
            let p = prove(src, opts);
            Ranked { index, errors: 0, failed: p.diags.len(), verified: p.verified }
        })
        .collect();
    out.sort_by_key(|r| (r.errors, r.failed, std::cmp::Reverse(r.verified), r.index));
    out
}
