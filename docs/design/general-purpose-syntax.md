# General-purpose syntax informed by Sage

Keep one spelling for each operation. A reader should be able to follow a failure from
its return type, find every effect reachable from a call, and see state changes in a
machine. Those checks apply equally to a command-line utility and a tot.

The comparison follows [#133] and its references to the [Sage README](https://github.com/sagelang/sage)
and [RFCs 0003, 0007, 0013 and 0018](https://github.com/sagelang/rfcs).
The [grammar](../grammar/tato.ebnf) describes what parses today. **Proposed** means
the recommendation concerns future work. Rows tracked here by [#133] record a syntax
decision without promising an implementation.

## Values and control flow

| Sage form | tato today | Fit | Recommendation | Issue |
| --- | --- | --- | --- | --- |
| `fn name(x: Int) -> T { ... }` | Same signature and braces | Fits | Keep annotated boundaries, including effects and contracts. | [#133] |
| `let` | Immutable binding, inferred type | Fits | Keep local inference. | [#133] |
| `record` | `type Name = { ... }` | Fits with changes | Keep named fields under `type`. | [#133] |
| `enum` | `type Name = A \| B` | Fits with changes | Keep variants under the same `type` keyword. | [#133] |
| Exhaustive `match` | Checker requires coverage | Fits | Keep coverage checks when variants change. | [#133] |
| `Option<T>`, `Result<T, E>` | Built-in types | Fits | Keep absence and failure distinct. | [#68] |
| User generics `<T>` | Only built-in type constructors take arguments | Fits | Proposed: allow parameters on functions and types before adding bounds. | [#135] |
| Closures `\|x: Int\| ...` | No function values | Fits with changes | Proposed: start with named callbacks to `fold`. Require function types to carry effects before accepting closures. | [#89] |
| `for` | Recursion | Fits with changes | Proposed: prefer one `fold` expression. Consider `for` only if it lowers to the same checked operation. | [#89] |
| `while`, `loop`, mutation | No reassignment | Conflicts | Pass updated state explicitly so contracts can relate inputs to outputs. | [#89] |
| `Float` | Only `Int` for numbers | Fits with changes | Proposed: decide rounding and comparison semantics before choosing floats or decimals. | [#108] |
| `Map` | Lists, no map type | Fits | Proposed: add immutable `Map<K, V>` with explicit missing keys. | [#106] |
| Tuples | Records, no tuples | Fits | Defer positional products. Use field names to distinguish values of the same type. | [#133] |
| `"{x}"` | Braces in text are literal | Fits | Proposed: interpolate values without implicit effectful conversions. | [#5] |
| `++` | Text concatenation uses `+` | Conflicts | Keep a single text concatenation operator. | [#133] |
| `//` | Only `///` before an item | Conflicts | Keep documentation attached to declarations. | [#133] |
| Statement terminator `;` | A separator inside blocks | Fits with changes | Separate steps with `;` and end with a value. For Unit, write `{ f(); () }`, never `{ f(); }`. | [#133] |

## Failure and authority

| Sage form | tato today | Fit | Recommendation | Issue |
| --- | --- | --- | --- | --- |
| `fails` | Failure in the return type | Fits with changes | Keep `Result`. Proposed: reject discarded results. | [#68] |
| `try` | Postfix `?` propagates `Err` | Fits with changes | Keep `?` as the propagation form. | [#68] |
| `catch { fallback }` | Match `Ok` and `Err` | Fits with changes | Prefer `match`. Any proposed shorthand must check both branches and count fallback effects. | [#133] |
| `on error(e)` | No implicit handler | Conflicts | Handle errors at the call site or propagate them in the signature. | [#68] |
| `use Http`, `use Fs` | Transitive `uses {net}` and other built-in effects | Fits with changes | Proposed: declare host effects in signatures. Importing a name must grant no authority. | [#86] |
| `agent`, `on start` | Functions and machines, no agent declarations | Conflicts | Use explicit entry functions and machine transitions for lifecycle rules. | [#133] |
| `summon`, `await`, `yield` | No task syntax | Fits with changes | Proposed: define task lifetime, cancellation and effect propagation before choosing syntax. | [#139] |
| `divine` | No model primitive | Conflicts | Proposed: use an ordinary extern model effect with recorded replies. This differs from the earlier `think` sketch. | [#92] |
| Supervisors | No supervisor syntax | Conflicts | Keep restart policy in library code with visible failure transitions. | [#133] |
| `@persistent` | No automatic persistence | Conflicts | Proposed: expose storage through explicit host effects. | [#86] |

For example, passing a network callback to a proposed `fold` must make the caller
declare `net`. A project rule forbidding `net` must still find the call through
the callback, and a pure contract must reject it. Preserve the call chain, stable
diagnostic code and checked fixes in JSON ([#19]). A library wrapper must likewise
leave machine transitions and `never` checks visible to the verifier ([#133]).

## Files and native code

| Sage form | tato today | Fit | Recommendation | Issue |
| --- | --- | --- | --- | --- |
| `mod`, `use`, `pub` | Single file | Fits with changes | Proposed: one module per file, qualified calls and explicit public items. | [#48] |
| `use a::*`, `as` | No imports | Conflicts | Reject globs and aliases so every use has one searchable name. | [#48] |
| `grove.toml` | No package manifest | Fits | Proposed: specify package roots and dependencies separately from effect grants. | [#134] |
| Rust-backed `extern fn` | Fixed built-ins | Fits with changes | Proposed: check types and declared effects at the host boundary. | [#118] |
| Compile to Rust | Interpreter and experimental JIT | Fits | Proposed: evaluate Rust as a backend against interpreter results, contract failures and JSON diagnostics. | [#137] |

## One file that checks today

The first function handles absence locally. The second propagates a failed post.
The final expression in each block supplies its value.

```tato
type Ticket = { title: Text }
type Lane = Support | Sales

/// Choose a label even when routing has not finished.
fn label(ticket: Ticket, lane: Option<Lane>) -> Text {
  let prefix = match lane {
    None => "pending",
    Some(value) => match value { Support => "support", Sales => "sales" }
  };
  prefix + ": " + ticket.title
}

fn submit(ticket: Ticket) -> Result<Unit, Text> uses {net}
  requires text.len(ticket.title) > 0
{
  net.post("https://example.org/tickets", label(ticket, None))?;
  Ok(())
}
```

[#5]: https://github.com/cargopete/tato/issues/5
[#19]: https://github.com/cargopete/tato/issues/19
[#48]: https://github.com/cargopete/tato/issues/48
[#68]: https://github.com/cargopete/tato/issues/68
[#86]: https://github.com/cargopete/tato/issues/86
[#89]: https://github.com/cargopete/tato/issues/89
[#92]: https://github.com/cargopete/tato/issues/92
[#106]: https://github.com/cargopete/tato/issues/106
[#108]: https://github.com/cargopete/tato/issues/108
[#118]: https://github.com/cargopete/tato/issues/118
[#133]: https://github.com/cargopete/tato/issues/133
[#134]: https://github.com/cargopete/tato/issues/134
[#135]: https://github.com/cargopete/tato/issues/135
[#137]: https://github.com/cargopete/tato/issues/137
[#139]: https://github.com/cargopete/tato/issues/139
