# sabotage: break Raft, see who notices

Every function in the Raft core and all three of its machines, broken in every way a fixed set of edits can manage, one edit per build: 458 edits, 458 builds. Each build goes through `tato check`, `tato test` and `tato run`, and the grid shows what stopped it.

```sh
examples/demos/sabotage/run.sh
```

`--list` prints every edit and its fate. `--every 10` tries one edit in ten.

## What you should see

```text
376 of 458 caught (82%) in 8.4 s on 18 cores
   205 stopped by the compiler, before a line ran
    74 stopped by a contract at runtime
    82 stopped by a test or a runtime error
    15 never finished and were killed
    82 got away: 35 changed the trace, 47 changed nothing this scenario shows
```

After the Roadmap 3 checker changes, `--fast` still catches 376 of 458 edits (205 at compile time).

The counts have come out the same on every run, on an 18-core Mac and in a Linux container with two cores. The time has not: 7 to 13 s on the Mac, 49 s on the two cores. A build that takes far longer than a healthy one counts as hung, so a very slow machine could still move that line.

## The edits

Flip a comparison, shift one by one (`<` to `<=`), swap `+` and `-`, swap `&&` and `||`, change a constant, drop a `!`, take the wrong branch, swap two neighbouring arguments, forget a `match` case, delete or rewire a machine transition, and read the clock inside the core. Nothing is sampled: every place an edit fits is tried.

Contracts, rules, `never` lines and tests are left alone, since they are what is being tested. So is `-` in place of `+` on Text: it cannot type-check, and counting it would add about a hundred easy catches to the compiler's score. Every build still parses, which `tests/demos.rs` checks, so none is caught over a typo.

## What got away

82 builds. Most of the 35 that changed the trace only garble its notes, but not all: some make `raft_replicas` count servers that do not have an entry, and nothing in the example objects. That is a hole in the example's contracts, and finding holes is what this is for. The 47 others include edits that make no difference, such as `max(a, b)` for `max(b, a)`, and transitions the scenario never takes.

This measures one program and its contracts. It is not a bug-catching rate for tato in general. A `tato mutate` command that does the same to any file is planned in [#63](https://github.com/cargopete/tato/issues/63).
