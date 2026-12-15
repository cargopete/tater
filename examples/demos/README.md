# Demos

Five demos, each one script. Once built they run offline and take under a minute. Four need nothing but Rust and a checkout. The last one waits for a branch.

### [fix-loop](fix-loop/): eight faults in Raft, one tot, two rounds

```sh
examples/demos/fix-loop/run.sh
```

![A tot repairs eight faults planted in a 996-line Raft core, guided by tato's errors](fix-loop/demo.gif)

### [arena](arena/): eight tots answer, verify picks the winner

```sh
examples/demos/arena/run.sh
```

![Eight tots race to plan the shortest round trip through 40 Bulgarian towns](arena/demo.gif)

### [sabotage](sabotage/): 458 ways to break Raft, and who notices

```sh
examples/demos/sabotage/run.sh
```

![A grid of 458 sabotaged builds fills in as the compiler, contracts and tests catch them](sabotage/demo.gif)

### [needle](needle/): three bugs in a million lines

```sh
examples/demos/needle/run.sh
```

![tato check finds three hidden bugs in a million generated lines in under a second](needle/demo.gif)

### [million-tots](million-tots/): a million tots, all alive at once

**Needs branch `pete/cranelift-tots`, which is not on main yet.** Until it is, the script says so and stops.

```sh
examples/demos/million-tots/run.sh
```

![A million tots in a field with the word TATO cut out pass on how far the nearest potato is](million-tots/demo.gif)

## What is real

| | Computed on your machine, every run | Recorded | Set up by us |
|---|---|---|---|
| fix-loop | Planting the faults, applying each edit, every `tato check`, `test` and `run`, the lock on the specification | The tot's replies, from five live runs made side by side. All five are included; the demo shows the first | The faults, picked by seed from everything tato can detect |
| arena | Every check, verify and score, the baseline, the map | The eight replies, from one live run, the first with this exact task | The "control" row is a cheat we wrote to show verify rejecting one |
| sabotage | Everything | Nothing | The edits are mechanical, not written by a model |
| needle | Everything | Nothing | The million lines come from one template, and the bugs are planted |
| million-tots | Everything | Nothing | The tots are small actors, not model calls. Their decision is compiled tato, the rest of them is Rust |

Replays keep the recorded timing, sped up by the factor shown on screen. If tato starts judging a recorded reply differently, the demo says so and `cargo test` fails.

tato has no `tot`, `arena` or `verify` syntax yet. In fix-loop and arena a tot is a model call made by the demo's driver, the arena is a Rust program, and verify is a tato file of tests and contracts. The syntax is planned in [#10](https://github.com/cargopete/tato/issues/10), [#29](https://github.com/cargopete/tato/issues/29) and [#30](https://github.com/cargopete/tato/issues/30).

## Calling a model yourself

Nothing here calls a model unless you pass `--live` and set `TATO_TOT_CMD` to a command that reads a prompt on stdin and prints the reply. [common/claude.sh](common/claude.sh) is one that uses the Claude Code CLI and `jq`, and it costs whatever your plan says it costs.

```sh
TATO_TOT_CMD=examples/demos/common/claude.sh examples/demos/fix-loop/run.sh --live
```

The command gets `TOT_MODEL`, `TOT_EFFORT` and `TOT_SYSTEM` in its environment. Add `--save file.json` to keep the replies. All a tot learns about tato beforehand is [common/primer.md](common/primer.md), 725 words: the language tour from the main README at the time of recording.

## Recording

```sh
examples/demos/record.sh fix-loop arena sabotage needle million-tots
```

Each demo has a [VHS](https://github.com/charmbracelet/vhs) script, `demo.tape`. The recordings here were made on an Apple M5 Pro with 18 cores.
