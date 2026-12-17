#![cfg(feature = "wasm")]

use tato::{check_source, interp::Interp, jit::Jit};
use wasmtime::{Engine, Instance, Module, Store};

fn agrees(src: &str) {
    let (items, diagnostics) = check_source(src);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let items = items.unwrap();
    let interpreted = Interp::new(src, &items).run_main();
    let jit = Jit::compile(src, &items).unwrap();
    let native = jit.function("main").unwrap().call(&[]);
    let bytes = tato::wasm::compile(src, "main").unwrap();
    let engine = Engine::default();
    let module = Module::new(&engine, bytes).unwrap();
    assert_eq!(module.imports().count(), 0, "pure tots have no host capabilities");
    let mut store = Store::new(&engine, ());
    let instance = Instance::new(&mut store, &module, &[]).unwrap();
    let wasm = instance.get_typed_func::<(), i64>(&mut store, "main").unwrap().call(&mut store, ());
    match interpreted {
        Ok(tato::interp::Value::Int(value)) => {
            assert_eq!(native.unwrap(), value);
            assert_eq!(wasm.unwrap(), value);
        }
        Err(_) => {
            assert!(native.is_err());
            assert!(wasm.is_err());
        }
        other => panic!("unexpected result: {other:?}"),
    }
}

#[test]
fn scalar_subset_agrees() {
    for body in ["1 + 2 * 3", "-7 / 3", "if !false && (true || todo()) { 42 } else { todo() }", "{ let x = 7; let x = x + 1; x }", "{ assert(true); 9 }"] {
        agrees(&format!("fn main() -> Int {{ {body} }}"));
    }
    agrees("type Side = Buy | Sell\nfn fee(s: Side) -> Int { match s { Buy => 2, Sell => 3 } }\nfn main() -> Int { fee(Sell) }");
    agrees("fn sum(n: Int, acc: Int) -> Int { if n == 0 { acc } else { sum(n - 1, acc + n) } }\nfn main() -> Int { sum(2000, 0) }");
    agrees("fn fib(n: Int) -> Int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }\nfn main() -> Int { fib(12) }");
    agrees("fn f(n: Int) -> Int requires n > 0 ensures result > n { n + 1 }\nfn main() -> Int { f(4) }");
}

#[test]
fn failures_trap_instead_of_wrapping() {
    agrees("fn down(n: Int) -> Int { if n == 0 { 0 } else { down(n - 1) } } fn main() -> Int { down(10001) }");
    for body in [
        "9223372036854775807 + 1",
        "(-9223372036854775807 - 1) - 1",
        "3037000500 * 3037000500",
        "(-9223372036854775807 - 1) * -1",
        "-1 * (-9223372036854775807 - 1)",
        "-(-9223372036854775807 - 1)",
        "1 / 0",
        "(-9223372036854775807 - 1) / -1",
        "{ assert(false); 0 }",
        "todo()",
    ] {
        agrees(&format!("fn main() -> Int {{ {body} }}"));
    }
    agrees("fn f(n: Int) -> Int requires n > 0 { n }\nfn main() -> Int { f(0) }");
    agrees("fn f(n: Int) -> Int ensures result > n { n }\nfn main() -> Int { f(0) }");
}

#[test]
fn rejects_unsupported_and_invalid_entries() {
    assert!(tato::wasm::compile("fn main() -> Int uses {net} { 1 }", "main").is_err());
    assert!(tato::wasm::compile("fn main() -> Text { \"heap\" }", "main").is_err());
    assert!(tato::wasm::compile("fn main() -> Int { 1 }", "missing").is_err());
    assert!(tato::wasm::compile("fn main() -> Int { false }", "main").is_err());
    assert!(tato::wasm::compile("fn main() -> Unit uses {io} { io.print(1) }", "main").is_err());
}

#[test]
#[ignore = "measurement; run with --release --ignored --nocapture"]
fn instantiation_measurement() {
    let bytes = tato::wasm::compile("fn main() -> Int { 42 }", "main").unwrap();
    let engine = Engine::default();
    let module = Module::new(&engine, &bytes).unwrap();
    let started = std::time::Instant::now();
    for _ in 0..1000 {
        let mut store = Store::new(&engine, ());
        let instance = Instance::new(&mut store, &module, &[]).unwrap();
        assert_eq!(instance.exports(&mut store).filter_map(|e| e.into_memory()).count(), 0);
    }
    println!("store + instance: {:?}/tot; module: {} bytes; linear memory: 0 bytes (excludes runtime allocations)", started.elapsed() / 1000, bytes.len());
}

#[test]
fn entry_abi_and_unreachable_effects() {
    let src = "fn unused() -> Unit uses {io} { io.print(1) }\nfn entry(n: Int, b: Bool) -> Int { if b { n + 1 } else { n } }";
    let engine = Engine::default();
    let module = Module::new(&engine, tato::wasm::compile(src, "entry").unwrap()).unwrap();
    assert_eq!(module.imports().count(), 0);
    assert_eq!(module.exports().count(), 1);
    let mut store = Store::new(&engine, ());
    let instance = Instance::new(&mut store, &module, &[]).unwrap();
    let entry = instance.get_typed_func::<(i64, i64), i64>(&mut store, "entry").unwrap();
    assert_eq!(entry.call(&mut store, (41, 1)).unwrap(), 42);
    assert_eq!(entry.call(&mut store, (41, 0)).unwrap(), 41);
}
