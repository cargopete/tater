# Writing tato with compiler feedback

Start with the [results](results.md) and open any program to see its two acceptance
tests. The [transcripts](transcripts.json) pair each task prompt with a compact
edit history. These are curated local exercises with deliberately introduced
mistakes. They measure how the checker and tests respond to fixed submissions.
They cannot estimate a model's first-try success rate or API cost.

For example, the shipping draft used `p.grams / 500`. It checked clean, but the
500 g assertion failed with E0405. Subtracting one gram before integer division
keeps the first 500 g in the base price. The receipt draft instead needed an
effect declaration. Replay verifies that the safe fixer produces that exact edit.

From the repo root, after Cargo dependencies are cached:

```sh
cargo test --locked --offline --test agents
./examples/agents/results.sh  # regenerate results.md
cargo run --offline -- check examples/agents/shipping.tato
cargo run --offline -- test examples/agents/shipping.tato
```

The native CI workflow runs the replay through Cargo's integration tests.
Replay undoes the edits in reverse order to recover each initial submission,
then checks each round with the same library functions as the CLI. Each
`before` and `after` must identify one unique fragment. A clean check runs
the acceptance tests. The ordered diagnostic codes must match `seen`, and
the last submission must match the checked-in file and pass every test.

- Rounds include the initial submission and every resubmission through green.
- Diagnostics include repeated codes across rounds. Each replacement counts as one fix.
- Source tokens count the finished program and tests using tato's lexer, excluding
  EOF. Model token usage was unavailable. Keep these counts separate from
  [live authoring measurements](../../bench/README.md).

Replay makes no model calls. Get Pete's approval before any paid live recording.
