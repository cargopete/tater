# needle: three bugs in a million lines

The demo generates a million lines of tato, 24,391 small order services, and hides three bugs at random places. Then it runs `tato check` on the file.

```sh
examples/demos/needle/run.sh
examples/demos/needle/run.sh --seed 7          # hide them somewhere else
examples/demos/needle/run.sh --lines 5000000   # a bigger haystack
```

## What you should see

```text
1,000,032 lines checked in 0.78 s, one thread, from a cold start
1.28 million lines a second: read, lex, parse, types, effects, machines, rules. No code generation.
3 planted, 3 found, no false alarms
```

The bugs: a checkout that reaches the network without declaring it, an order that can go from paid back to draft although a `never` line forbids it, and a `match` that forgets a state. `tato fix` repairs the first, which has one right answer, and leaves the other two for someone to decide.

## What the number means

Wall time of one `tato check` process, start to exit, on an Apple M5 Pro. It was 0.77 to 0.83 s across our runs, with other work going on. It covers the front end only: tato runs programs in an interpreter and generates no code, so this is not a full compile. The lines all come from one template, so a real million-line program, with bigger functions and more names in common, may check at a different speed. On this repository's own `raft.tato`, 996 lines, checking takes 3.7 ms, process start included.
