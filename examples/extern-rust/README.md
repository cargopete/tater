# Answering tato calls in Rust

This example requires a tato CLI with `--host` support ([PR #94](https://github.com/cargopete/tato/pull/94)).
From the repository root, run

```sh
TATO=/path/to/tato sh examples/extern-rust/test.sh
```

The script builds the host, inserts its generated declarations into
`main.tato.in`, checks the resulting program and runs it against the host.
It compares stdout byte for byte with

```text
Hello, Ada!
42
```

Then it changes the declared return type of `greet` to `Int` and checks
that tato reports E0706 when the Rust function returns text.

## Writing a host

Depend on the local `tato-host` crate and `serde` with the `derive` feature.
In [main.rs](main.rs), `args!` defines each argument struct and records
its fields in declaration order. Register a function taking that struct and
returning `Result<T, E>`. The host serializes successes and sends the display
text of errors to the caller. Reserve stdout for replies and log to stderr.

`Host::declarations()` uses the parameter types and the function's success
type. Run `cargo run --example extern-rust -- --declarations` to see the result.
The built-in mappings cover `i64`, `String`, `bool` and `()`. For records,
implement `TatoType` with the tato type name, derive the appropriate serde
traits and define the matching record in tato. The program also declares
the effects named at registration.
