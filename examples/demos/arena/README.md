# arena: eight tots, one task, the best verified answer wins

A potato van has to visit 40 Bulgarian towns and come home. Eight tots, from three models at three effort levels, each write a route planner in tato. They all get [the same task](task.md) and a one-page [tour of the language](../common/primer.md). Every planner goes through `tato check` and the same verify block, then gets a score on a map the tots never see. The shortest valid route wins.

```sh
examples/demos/arena/run.sh
```

`--fast` skips the animation and `--speed 1` replays at the speed it happened.

## What you should see

```text
tot-8 wins: opus medium, 2,061.8 km
626.1 km shorter than always driving to the nearest town
8 of 8 verified; 8 of 8 passed tato check first try
without verify the planted cheat would have won: 1,222.8 km, by going home halfway
```

| Tot | Model | Reply | Tokens | Route |
|---|---|---|---|---|
| tot-1 | haiku, low | 36.1 s | 8,590 | 2,087.4 km |
| tot-2 | haiku, low | 26.8 s | 6,346 | 2,634.3 km |
| tot-3 | haiku, medium | 37.8 s | 9,100 | 2,087.4 km |
| tot-4 | haiku, high | 84.3 s | 20,001 | 2,087.4 km |
| tot-5 | sonnet, low | 25.9 s | 3,699 | 2,087.4 km |
| tot-6 | sonnet, medium | 30.7 s | 4,453 | 2,087.4 km |
| tot-7 | opus, low | 26.8 s | 3,119 | 2,087.4 km |
| tot-8 | opus, medium | 89.4 s | 10,613 | 2,061.8 km |

Six tots get stuck at the same 2,087.4 km. The last one to finish gets past it. `run.sh --solve` runs a separate local search over the same map, 20,000 rounds in Rust, and it finds nothing shorter than 2,061.8 km either.

This is one task and one run. It says nothing about which model is better.

## The verify block

[verify.tato](verify.tato) is ordinary tato. `arena_tour` wraps the answer in a contract, `ensures arena_visits(result, ...)`, so a route that misses or repeats a town is an error rather than a good score. Four tests cover no towns, one town, two in one spot, and a ring that must be driven around. A rejected tot gets the error back and has three rounds in all; in this recording nobody needed a second.

The "control" row shows why it matters. [cheat.tato](cheat.tato), which we wrote, goes home halfway and scores 1,222.8 km. Without verify it would win.

## What is recorded

The eight replies, from one live run on 2026-12-15, the first with this task and verify block. An earlier trial of 10 tots with a slightly different prompt is not included: 7 passed `tato check` first try and 3 did not, 2 of them because they used `%`, which tato does not have. The models were claude-haiku-5-5, claude-sonnet-5-5 and claude-opus-5-5. The planners ran within the 10 seconds they were told: the slowest took 2.1 s.

Town positions are approximate, and distances are straight lines.
