# The tato standard library

Standard modules ship in the binary. Call them directly, for example
`text.len("café")`. When [imports](https://github.com/cargopete/tato/issues/48)
land, `use std.text` will expose that same namespace. Keep existing qualified
calls working as aliases of the built-in modules.

## Adding a binding

- Use `snake_case` for both parts of a module-qualified name. Pick one verb
  per job and avoid synonyms.
- Pure functions declare no effects. Declare every interaction with the
  outside world so rules and `tato view` can see it. Today the checker knows
  `io`, `net` and `time`. Add `fs`, `env`, `process` and `rand` with their modules.
  The current `net.post` stub prints the proposed request and declares `net`.
- Return `Option<T>` for absence and `Result<T, E>` when callers need a reason.
  For example, `list.get` returns `None` for a negative index. Reserve panics
  for programmer errors and document every such precondition.
- Add the signature, effects, `///` description and one runnable example to
  [the registry](../src/stdlib.rs). The example is the body of a tato test.
  Use deterministic assertions and avoid live services. Implement the call
  in the interpreter and register any new namespace in the checker.
- Run `cargo run -- doc --std` and replace the text between the stdlib
  markers in the README with its output. Run `cargo test --test cli` to
  check the table, validate the index and run the examples with `tato test`.

## Reading the index

`tato doc --std` prints the library table. In signatures, `_` accepts any
value and `T` denotes a shared element type. `tato doc --std --json` returns
an array of signatures, effects, descriptions and examples following
[the JSON Schema](stdlib.schema.json). An empty effects array means pure.
Language constructs such as `assert` and constructors such as `Some` are
outside the module index.

## Delivery order

Start with [the first core slice](https://github.com/cargopete/tato/issues/89)
and the pure modules [text](https://github.com/cargopete/tato/issues/105),
[collections](https://github.com/cargopete/tato/issues/106),
[math](https://github.com/cargopete/tato/issues/108),
[JSON](https://github.com/cargopete/tato/issues/107) and
[encoding](https://github.com/cargopete/tato/issues/109).
Also track [regex](https://github.com/cargopete/tato/issues/110) and
[testing](https://github.com/cargopete/tato/issues/115).

Wait for [#86](https://github.com/cargopete/tato/issues/86) before expanding
effectful modules. These cover [time](https://github.com/cargopete/tato/issues/111),
[io and fs](https://github.com/cargopete/tato/issues/112),
[HTTP](https://github.com/cargopete/tato/issues/113),
[process and env](https://github.com/cargopete/tato/issues/114),
[concurrency](https://github.com/cargopete/tato/issues/116) and
[rand](https://github.com/cargopete/tato/issues/117).
