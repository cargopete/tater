# Embedding tato

The checker and tool runner are a library. Its Rust API is unstable until 1.0; the C ABI is
feature-gated and also builds for WebAssembly.

## Rust

```rust
let (items, diags) = tato::check_source(src);
let json = tato::check_json("file.tato", src);     // same NDJSON as `tato check --json`
let (fixed, edits) = tato::fix_source(src);
let results = tato::run_tests(src, &items.unwrap());
let schemas = tato::tool_schemas(&items.unwrap());
```

See the crate docs (`cargo doc --open`) for every function and type.

## C

Build with the `ffi` feature, include `tato.h`, and link the static library:

```sh
cargo build --release --features ffi
cc -Iexamples/embed examples/embed/check.c target/release/libtato.a \
   -lpthread -ldl -lm -o target/embed-check
./target/embed-check tests/golden/shop.tato
```

`check.c` reads a file, calls `tato_check_json_file(base_name, src)` and prints exactly the
NDJSON of `tato check <file> --json`, exiting 0 when it checks clean and 1 on diagnostics.
`tato_check_json(src)` is the same with `"<embedded>"` as the file name. Free results with
`tato_free`. `./examples/embed/run.sh` builds and diffs both files.

## WebAssembly

The same exports build as a WebAssembly cdylib with the `wasm` feature (which enables `ffi`):

```sh
cargo build --lib --release --target wasm32-wasip2 --features wasm
```

In linear memory, allocate `len + 1` bytes with `tato_alloc`, write the UTF-8 source and a NUL
terminator, call `tato_check_json` (or `tato_check_json_file`), read the NUL-terminated NDJSON,
then free the source with `tato_dealloc(ptr, len + 1)` and the result with `tato_free`.
