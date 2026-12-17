# extern rust block

A Rust source file is compiled and linked into a native tato binary.

```sh
tato build examples/extern-rust-block -o /tmp/extern-rust-block
/tmp/extern-rust-block          # prints: answer 42: rust
tato run examples/extern-rust-block/main.tato   # uses the cached build
```

The Rust functions live in `impl.rs` and use the corresponding Rust types:
`Int` is `i64`, `Bool` is `bool`, `Text` is `String`, `Unit` is `()`,
`List<T>` is `Vec<T>`, `Option<T>` is `Option<T>`, `Result<T, E>` is
`Result<T, E>`, records are structs and sums are enums.

Effects on an `extern fn` are declared on the tato side and checked by the
tato checker like any other function's. The Rust side is native code and is
not inspected, so it cannot add undeclared effects to the tato signature:
whatever the Rust body does is a promise the declaration makes. Rust code
that prints or talks to the network must be declared with the matching
`uses {io}` / `uses {net}`, and callers need the effect too.
