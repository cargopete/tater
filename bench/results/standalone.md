# Standalone builds

Measured 2026-12-17 on x86-64 Linux with rustc 1.100.0. One warm run per file,
using the debug CLI and the default stripped, unoptimised host executable.
Wall time includes checking, emitting Rust, compiling the runtime and linking.

| Program | Wall seconds | Bytes | Native functions |
|---|---:|---:|---:|
| examples/shop.tato | 0.682 | 1,457,456 | 0 / 4 |
| examples/nuthatch/indexer.tato | 0.678 | 1,478,184 | 3 / 49 |
| examples/raft/raft.tato | 0.715 | 1,496,480 | 0 / 92 |

To repeat, run `cargo build`, then for each file run
`time target/debug/tato build "$file" -o target/standalone` and
`wc -c < target/standalone`. These numbers measure packaging cost, not execution speed.

## Backend choice

The Cranelift JIT produces code in the running process. Reusing its lowering would
give wider scalar coverage but would also require object emission, relocation and a
link interface to the interpreter. Generated Rust lets rustc link the same parser,
interpreter and diagnostic renderer with ordinary Rust calls. The CLI carries those
modules, so building needs no checkout, Cargo or dependency download.

The executable parses its embedded source at startup. Pure Int and Bool expressions
with parameters, literals, operators and conditionals can run as native Rust.
Calls, statements, contracts and richer types stay interpreted. A checked arithmetic
trap hands the pure call back to the interpreter to preserve its diagnostic span.
