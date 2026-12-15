# million-tots: a million tots, all alive at once

A field with a tot on every square, a million of them. Each knows its four neighbours and nobody else. A few potatoes land. Whoever hears of a shorter way to one remembers it and tells the neighbours, and when nobody has news left, everybody knows how far the nearest potato is.

**This needs branch `pete/cranelift-tots`**, which brings the tots runtime and the JIT and is not on main yet. Without it, `run.sh` says so and stops. With it, `run.sh` builds with `--features jit,tots`, and the JIT wants Rust 1.97 or later.

```sh
examples/demos/million-tots/run.sh
examples/demos/million-tots/run.sh --cores 1
examples/demos/million-tots/run.sh --tots 10000000 --rounds 1   # takes about 3 GB of memory
```

## What you should see

```text
1,000,000 tots spawned in 191 ms, and introduced to each other in 516 ms
1,000,000 alive at once on 18 cores, in 179 MB: 179 bytes each
...
round 12  1 potato   113,238,987 messages   394 ms  everybody knows

1,058,623,139 messages in 4.16 s: 254 million a second
every one of them went through compiled tato, contract included
12,000,000 answers compared with a plain search of the whole field: 0 wrong
```

In a terminal you also see the field, drawn some thirty times a second from what the tots know at that moment. The answers are the same every time. The number of messages is not, because it depends on who hears what first.

## What a tot is here

A small actor with its own state and mailbox. No model is called.

tato has no `tot` syntax yet, so the actor is written in Rust, in [field.rs](field.rs). What it makes of each message is tato: [hear.tato](hear.tato), checked, then compiled to machine code with its contract. To see the contract work, change `{ theirs + 1 }` to `{ theirs + 2 }` in a copy and pass it with `--hear copy.tato`. The first tot to get it wrong ends the show with E0404.

## What the numbers mean

They come from an Apple M5 Pro with 18 cores. Across more than fifteen runs, with the machine anywhere between quiet and badly overloaded by other work, the million took 60 to 240 ms to spawn and the messages went at 160 to 300 million a second. One core alone managed 31 million. Ten million tots also fit, in 1.8 GB, and that is the most we tried.

This shows what the runtime can carry. It is a poor way to search a field: one core with a plain search needs about 10 ms a round, and the crowd needs anything from 50 ms to 6 s, because most of the news is out of date by the time it arrives.
