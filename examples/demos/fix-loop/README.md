# fix-loop: a tot repairs broken tato

Eight faults are planted in the [Raft example](../../raft/), 996 lines of consensus code. A tot gets the broken file and what tato says about it, replies with edits, and goes round again until `tato check`, `tato test` and `tato run` are all green. [It is told](task.md) that the file was broken on purpose, but not how many faults there are or where, and it gets a one-page [tour of tato](../common/primer.md).

```sh
examples/demos/fix-loop/run.sh                       # the Raft core, six times as fast as it happened
examples/demos/fix-loop/run.sh --run 3 --speed 1     # another of the five recorded runs, in real time
examples/demos/fix-loop/run.sh --job raft-demo       # examples/raft/broken_demo.tato
examples/demos/fix-loop/run.sh --job nuthatch-demo   # examples/nuthatch/broken_demo.tato
```

## What you should see

```text
start
  no tato check    4 ms  10 errors
       E0201  365  argument 4 of `with_term` expects `Int`, found `Ballot`
       ...
round 1
    raft_on_timeout
    - let c = with_term(n, role, n.term + 1, ballot, n.id, [n.id]);
    + let c = with_term(n, role, n.term + 1, n.id, ballot, [n.id]);
    ...
  ok tato check    4 ms  clean
  no tato test     7 ms  FAILED. 8 passed; 2 failed
       E0403  346  contract `requires p >= 1` of `raft_vote_requests` failed
round 2
    raft_vote_requests
    - raft_vote_requests(n, p - 1, acc)
    + raft_vote_requests(n, p + 1, acc)
green after 2 rounds
7 of 8 functions read exactly as they did before we broke them
rewritten by the tot, and passing: raft_merge
the simulation's 74-line trace is identical to the original's
specification untouched: 155 locked items
```

The types find six of the faults. The tot spots the seventh, two swapped Ints, just by reading the code, in all five runs. It misses the eighth in all five, and a contract catches that one the moment the code runs. One of the six deletes the whole conflict case of `raft_merge`, the part that truncates a stale log, and the tot writes it again.

## Why it cannot cheat

Contracts, `never` lines, rules, tests and every function outside the Raft core are locked. An edit that changes any of them is refused, and the tot is told why. `tests/demos.rs` checks this with a reply that tries to delete a rule.

## All the recorded runs

All eleven were made side by side on 2026-12-15 with claude-haiku-5-5, and all eleven are here.

| Job | Green | Rounds | Model time | Tokens written |
|---|---|---|---|---|
| raft | 5 of 5 | 2 each | 35.5, 68.7, 71.1, 44.3, 75.2 s | 8,447 to 17,889 |
| raft-demo | 3 of 3 | 1 each | 12.9, 11.7, 10.6 s | 2,213 to 2,707 |
| nuthatch-demo | 3 of 3 | 1 each | 6.0, 5.4, 5.4 s | 820 to 989 |

Before that batch there were eight trial runs, which are not included: two of the raft job, green in 2 and 3 rounds, and six of the smaller jobs with a different prompt, all clean in one. Nothing failed, but nineteen runs on three files show that the loop works. They are not a success rate.

## The faults

`faults.txt` holds them. The [sabotage](../sabotage/) demo picked them: the first eight, in seeded order, that tato can detect, at most one per function. Faults tato cannot detect are left out, because a tot that only hears from tato would never learn of them. To pick others, run `examples/demos/sabotage/run.sh --pick 8 --seed 7`, put the list it ends with into `faults.txt`, and record with `--live --save`.

The replay harness explicitly grants `io,net,time` for its recorded repairs, and prints that grant. Plain `tato fix` does not grant capabilities.
