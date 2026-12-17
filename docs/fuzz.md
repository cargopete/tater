# `tato fuzz`

`tato fuzz <file>` treats every contract as a property test. For each `fn` that has an `ensures` and reaches no effect
(`uses {}` is empty, so nothing it calls does either), it makes inputs from the parameter types, keeps the ones that
meet every `requires`, and calls the function with contracts on. A call that breaks a contract, or fails at run time
(overflow, division by zero, a missing match arm, `todo()`, recursion too deep), is shrunk and printed as a call.

```
$ tato fuzz examples/shop.tato
fuzz shop.tato: seed 1, 100 inputs wanted per fn
price_total                  FAILED         tried     3, met requires     2
  price_total(Money { cents: 1317624576693539402 }, 7)
  E0406 integer overflow (shop.tato:21:18)
  first found as price_total(Money { cents: 9223372036854775806 }, 7)
  repeat: tato fuzz examples/shop.tato --seed 1 --fn price_total
```

The printed call is tato's own syntax, so it can be pasted into a `test` block.

## Flags

| Flag | |
|---|---|
| `--seed N` | The seed, default 1. The same program, seed and `--runs` give the same run |
| `--runs N` | Inputs that meet `requires` to try per fn, default 100 |
| `--fn NAME` | Only this fn. Each fn draws from its own stream, seeded from the seed and its name, so this repeats what the full run did for it |
| `--json` | One JSON object per fn, then a summary |

Exit code: `0` if no fn failed, `1` if one did (or the file does not check), `2` for usage.

## What is generated

- `Int`: a third of the time one of the ends of its range and other edges (`i64::MIN`, `i64::MAX`, `±2^62`, `±2^31`,
  `0`, `±1`, ...), a third small, a third a random number of random bits, so a product of two overflows often.
- `Bool`, `Text` (short, from a small alphabet that includes `"`, `\` and a newline), `Unit`.
- `List`, `Option`, `Result`, records, sums and machine states, built from their parts. Lengths and nesting grow
  as the run goes on; at the depth limit a recursive sum picks the variant that needs the fewest user types.

## Shrinking

A failing input is made smaller one argument at a time until no simpler input fails the same way (same code, same place in
the source): integers move toward zero, then back toward the original in halving steps so the edge of the failure is found;
lists and text lose items; `Some` becomes `None`; a variant becomes an earlier one with no fields; a machine state becomes an
earlier state. The unshrunk call is printed as `first found as`.

## Barely tested

Up to ten inputs are generated for each one wanted. If fewer than a tenth of the wanted inputs met `requires`, the fn is
reported as `BARELY TESTED` and counted in the summary, not as `ok`. (It does not change the exit code.)

## Limits

- Only fns that reach no effect are run, until a test can supply handlers (#53).
- A call that makes more than 20 000 calls is given up on: it is neither a failure nor a tested input.
- Generated inputs are well typed but not always reachable. A failure on a state the program can never be in
  says the contract is weaker than the code assumes, not that the program is wrong; the call it prints shows which.

## Measured

`tato fuzz` at its defaults (seed 1, 100 inputs wanted per fn), release build. "Tried" is how many inputs were generated before
the fn passed or failed; a failing fn stops at its first failure.

### `examples/raft/raft.tato` (19 fns with an `ensures`): 5 ok, 1 barely tested, 13 failed

| fn | tried | met `requires` | result |
|---|---|---|---|
| `max` | 100 | 100 | ok |
| `min` | 100 | 100 | ok |
| `majority` | 45 | 26 | FAILED |
| `set_int` | 1 | 1 | FAILED |
| `raft_adopt_term` | 183 | 100 | ok |
| `raft_on_timeout` | 42 | 41 | FAILED |
| `raft_on_request_vote` | 1000 | 9 | BARELY TESTED |
| `raft_on_vote` | 1000 | 17 | ok |
| `raft_on_append` | 17 | 1 | FAILED |
| `raft_advance_commit` | 77 | 10 | FAILED |
| `raft_on_append_ack` | 4 | 1 | FAILED |
| `raft_propose` | 3 | 3 | FAILED |
| `raft_handle` | 1 | 1 | FAILED |
| `replace_node` | 2 | 1 | FAILED |
| `sim_deliver` | 11 | 11 | FAILED |
| `sim_timeout` | 16 | 16 | FAILED |
| `sim_write` | 31 | 31 | FAILED |
| `sim_heartbeat` | 75 | 75 | FAILED |
| `sim_scenario` | 1 | 1 | ok |

### `examples/nuthatch/indexer.tato` (7 fns with an `ensures`): 2 ok, 5 failed

| fn | tried | met `requires` | result |
|---|---|---|---|
| `abs` | 87 | 87 | FAILED |
| `apply_transfer` | 271 | 100 | ok |
| `apply_fill` | 22 | 3 | FAILED |
| `replace_order` | 4 | 1 | FAILED |
| `notional` | 4 | 1 | FAILED |
| `process` | 41 | 41 | FAILED |
| `process_all` | 164 | 100 | ok |

### What the failures are

None of the example files is changed by this. The kinds below are read off the printed calls and the contracts (inferred, not proven); each is explained here, none is fixed.

- **Integer overflow at the ends of `Int`** (`majority(9223372036854775806)`, `abs(i64::MIN)`, `notional(...)`,
  `raft_on_timeout` at `term: i64::MAX`, `sim_timeout` and `sim_write` at `i64::MIN`). Real: the contracts say nothing
  about the range, and the code panics outside it. The fix is a `requires` that bounds the input, or checked arithmetic.
- **A helper called outside its intended precondition** (`set_int`, `replace_node` and `replace_order` with an index past
  the end of the list; `raft_advance_commit` and `sim_heartbeat` reaching `term_at` with a negative index;
  `raft_handle` and `sim_deliver` handed a message addressed to another node; `process` handed a ledger with a negative
  balance). The callers in the programs appear not to do this, but the contract does not forbid it. The fix is the missing `requires`.
- **A state the program probably cannot reach** (`apply_fill` with `filled` below zero, `raft_on_append`, `raft_on_append_ack` and
  `raft_propose` on nodes whose `commit` is negative or past the log). The `ensures` holds from every reachable state, and
  the generator does not know the invariants. Stating them as a `requires` on the function, or a type, is what makes them
  checkable.
- `raft_on_request_vote` is barely tested because `requires r.to == n.id` turns away almost every pair of random ids.

No proof was attempted; "reachable" above is a reading of the examples' own tests and `main`.
