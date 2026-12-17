//! `list.par_map`: it checks that the body is pure, and runs it across cores; with `--features jit`, an `Int` kernel runs
//! as vector code.

use std::collections::HashSet;
use std::sync::Mutex;
use tato::ast::Item;
use tato::check_source;
use tato::diag::{Diag, Span};
use tato::interp::{par_cores, Interp, Native, Value, PAR_CHUNK};

fn parse(src: &str) -> Vec<Item> {
    let (items, diags) = check_source(src);
    assert!(diags.is_empty(), "does not check: {:?}\n{}", diags.iter().map(|d| (&d.code, &d.message)).collect::<Vec<_>>(), src);
    items.unwrap()
}

fn codes(src: &str) -> Vec<String> {
    check_source(src).1.into_iter().map(|d| d.code.to_string()).collect()
}

const LIB: &str = "
fn build(n: Int, acc: List<Int>) -> List<Int> {
    if n == 0 { acc } else { build(n - 1, list.push(acc, n)) }
}

fn sum(xs: List<Int>, i: Int, acc: Int) -> Int {
    match list.get(xs, i) { Some(x) => sum(xs, i + 1, acc + x), None => acc }
}
";

fn program(f: &str, n: usize) -> String {
    format!("{}\n{}\nfn main() -> Int {{ sum(list.par_map({}, build({}, [])), 0, 0) }}\n", LIB, f, f.split('(').next().unwrap().trim_start_matches("fn "), n)
}

fn run(src: &str, native: Option<&dyn Native>) -> Result<Value, Diag> {
    let items = parse(src);
    let mut i = Interp::new(src, &items);
    i.native = native;
    i.run_main()
}

#[test]
fn maps_in_order() {
    let src = program("fn sq(x: Int) -> Int { x * x - 1 }", 300);
    let want: i64 = (1..=300).map(|x: i64| x * x - 1).sum();
    assert_eq!(run(&src, None).unwrap(), Value::Int(want));
    // Not a sum: the order shows.
    let src = format!("{}\nfn dub(x: Int) -> Int {{ x * 2 }}\nfn main() -> Bool {{ list.par_map(dub, [3, 1, 2]) == [6, 2, 4] }}", LIB);
    assert_eq!(run(&src, None).unwrap(), Value::Bool(true));
}

#[test]
fn works_on_other_types_and_on_nothing() {
    let src = "type Color = Red | Green\nfn name(c: Color) -> Text { match c { Red => \"r\", Green => \"g\" } }\nfn main() -> List<Text> { list.par_map(name, [Red, Green, Red]) }";
    assert_eq!(run(src, None).unwrap().to_string(), "[\"r\", \"g\", \"r\"]");
    let src = "fn id(x: Int) -> Int { x }\nfn main() -> List<Int> { list.par_map(id, []) }";
    assert_eq!(run(src, None).unwrap().to_string(), "[]");
}

#[test]
fn a_body_with_an_effect_is_refused() {
    let direct = "fn shout(x: Int) -> Int uses {io} { io.print(text.from_int(x)); x }\nfn main() -> List<Int> uses {io} { list.par_map(shout, [1]) }";
    assert_eq!(codes(direct), ["E0303"]);
    let through = "fn shout(x: Int) -> Int uses {io} { io.print(text.from_int(x)); x }\nfn wrap(x: Int) -> Int uses {io} { shout(x) }\nfn main() -> List<Int> uses {io} { list.par_map(wrap, [1]) }";
    assert_eq!(codes(through), ["E0303"]);
    let in_test = "fn now(x: Int) -> Int uses {time} { x + time.now() }\ntest \"t\" { assert(list.par_map(now, [1]) == []) }";
    assert_eq!(codes(in_test), ["E0303"]);
    let (_, d) = check_source(direct);
    assert!(d[0].message.contains("must be pure") && d[0].message.contains("io"), "{}", d[0].message);
    // The same body is fine to call one at a time.
    assert!(codes("fn shout(x: Int) -> Int uses {io} { io.print(text.from_int(x)); x }\nfn main() -> Int uses {io} { shout(1) }").is_empty());
}

#[test]
fn the_call_is_type_checked() {
    let head = "fn dub(x: Int) -> Int { x * 2 }\nfn two(a: Int, b: Int) -> Int { a + b }\n";
    assert_eq!(codes(&format!("{}fn main() -> List<Int> {{ list.par_map(nope, [1]) }}", head)), ["E0202"]);
    assert_eq!(codes(&format!("{}fn main() -> List<Int> {{ list.par_map(dub) }}", head)), ["E0205"]);
    assert_eq!(codes(&format!("{}fn main() -> List<Int> {{ list.par_map(two, [1]) }}", head)), ["E0205"]);
    assert_eq!(codes(&format!("{}fn main() -> List<Int> {{ list.par_map(dub, [\"a\"]) }}", head)), ["E0201"]);
    assert_eq!(codes(&format!("{}fn main() -> List<Text> {{ list.par_map(dub, [1]) }}", head)), ["E0201"]);
    assert_eq!(codes(&format!("{}fn main() -> List<Int> {{ let dub = 1; list.par_map(dub, [1]) }}", head)), ["E0202"]);
}

#[test]
fn a_failure_is_the_first_in_list_order() {
    let src = format!("{}\nfn inv(x: Int) -> Int {{ 10 / (x - 7) }}\nfn main() -> Int {{ sum(list.par_map(inv, build(500, [])), 0, 0) }}", LIB);
    let d = run(&src, None).unwrap_err();
    assert_eq!((d.code, d.message.as_str()), ("E0406", "division by zero"));
}

/// Asks to run nothing, and writes down which threads `f` was called on.
struct Spy(Mutex<HashSet<std::thread::ThreadId>>);

impl Native for Spy {
    fn call(&self, _: &str, _: &[Value], _: usize, _: Span) -> Option<Result<Value, Diag>> {
        self.0.lock().unwrap().insert(std::thread::current().id());
        None
    }
}

#[test]
fn runs_on_every_core() {
    let cores = par_cores();
    let n = PAR_CHUNK * cores * 2;
    let src = program("fn sq(x: Int) -> Int { x * x }", n);
    let spy = Spy(Mutex::new(HashSet::new()));
    let want: i64 = (1..=n as i64).map(|x| x * x).sum();
    assert_eq!(run(&src, Some(&spy)).unwrap(), Value::Int(want));
    let seen = spy.0.lock().unwrap();
    // `build` and `sum` run on one thread; the rest of the threads are the workers.
    assert!(cores == 1 || seen.len() >= 3, "{} threads on {} cores", seen.len(), cores);
}

#[cfg(feature = "jit")]
mod vector {
    use super::*;
    use tato::jit::{simd, Jit};

    fn kernel_src(body: &str) -> String {
        program(&format!("fn k(x: Int) -> Int {{ {} }}", body), 1)
    }

    fn fn_of<'a>(items: &'a [Item], name: &str) -> &'a tato::ast::FnDecl {
        items.iter().find_map(|i| if let Item::Fn(f) = i { (f.name == name).then_some(f) } else { None }).unwrap()
    }

    /// The listing for each architecture, which does not need the machine to be of that kind.
    #[test]
    fn emits_vector_instructions_on_x86_64_and_aarch64() {
        let src = kernel_src("x * 3 + 5 - x");
        let items = parse(&src);
        let f = fn_of(&items, "k");
        let x86 = simd::listing("x86_64", f).expect("a kernel").unwrap();
        // 128-bit integer lanes: loads and stores of a whole vector, and `paddq`/`psubq` on two `Int`s at a time.
        for op in ["movdqu", "paddq", "psubq"] {
            assert!(x86.contains(op), "no `{}` in:\n{}", op, x86);
        }
        let arm = simd::listing("aarch64", f).expect("a kernel").unwrap();
        for op in ["ldr q", "str q", ".2d"] {
            assert!(arm.contains(op), "no `{}` in:\n{}", op, arm);
        }
        assert!(arm.contains("add v") && arm.contains("sub v"), "{}", arm);
    }

    #[test]
    fn only_a_pure_arithmetic_fn_is_a_kernel() {
        let src = format!("{}\nfn a(x: Int) -> Int {{ x * x + 1 }}\nfn b(x: Int) -> Int {{ if x > 0 {{ x }} else {{ 0 }} }}\nfn c(x: Int) -> Int requires x > 0 {{ x }}\nfn d(x: Int, y: Int) -> Int {{ x + y }}\nfn e(x: Int) -> Int {{ x / 2 }}\nfn main() -> Int {{ 0 }}", LIB);
        let items = parse(&src);
        let is = |n: &str| simd::kernel_of(fn_of(&items, n)).is_some();
        assert_eq!([is("a"), is("b"), is("c"), is("d"), is("e")], [true, false, false, false, false]);
        assert!(simd::listing("x86_64", fn_of(&items, "b")).is_none());
    }

    #[test]
    fn matches_the_interpreter() {
        for body in ["x * x - 1", "-x", "x", "7", "(x + 1) * (x - 1) * 2 - -x"] {
            for n in [0usize, 1, 3, 4, 5, 63, 64, 300, 1030] {
                let src = format!("{}\nfn k(x: Int) -> Int {{ {} }}\nfn main() -> List<Int> {{ list.par_map(k, build({}, [])) }}", LIB, body, n);
                let items = parse(&src);
                let jit = Jit::compile(&src, &items).unwrap();
                assert!(jit.is_kernel("k"), "{}", body);
                let (a, b) = (run(&src, None).unwrap(), run(&src, Some(&jit)).unwrap());
                assert_eq!(a, b, "{} on {} elements", body, n);
                let Value::List(vs) = a else { panic!() };
                assert_eq!(vs.len(), n);
            }
        }
    }

    #[test]
    fn the_kernel_really_runs() {
        let src = kernel_src("x * 2 + 1");
        let items = parse(&src);
        let jit = Jit::compile(&src, &items).unwrap();
        let xs: Vec<i64> = (-5..=6).collect();
        let mut out = vec![0; xs.len()];
        assert!(jit.map_ints("k", &xs, &mut out));
        assert_eq!(out, xs.iter().map(|x| x * 2 + 1).collect::<Vec<_>>());
        assert!(!jit.map_ints("build", &xs, &mut out), "not a kernel");
    }

    #[test]
    fn overflow_is_left_to_the_scalar_path() {
        let src = format!("{}\nfn k(x: Int) -> Int {{ x * 4 }}\nfn main() -> List<Int> {{ list.par_map(k, [1, 4611686018427387904, 3]) }}", LIB);
        let items = parse(&src);
        let jit = Jit::compile(&src, &items).unwrap();
        let mut out = vec![0; 3];
        assert!(!jit.map_ints("k", &[1, 1 << 62, 3], &mut out), "the range may overflow");
        assert!(jit.map_ints("k", &[1, 1 << 60, 3], &mut out));
        let (a, b) = (run(&src, None).unwrap_err(), run(&src, Some(&jit)).unwrap_err());
        assert_eq!((a.code, &a.message), ("E0406", &b.message));
        assert!(a.message.contains("overflow"), "{}", a.message);
    }
}
