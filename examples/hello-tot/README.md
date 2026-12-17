# hello-tot

A small tot in tato. It wakes, thinks of a reply, says it, and is done.

```sh
tato run main.tato      # hello, world. I am a tot.
tato test main.tato     # test result: ok. 3 passed; 0 failed
tato view main.tato     # fn greet(name: Text) -> Result<Tot, Text>  [uses {io}]
```

`tato view` is the reviewer's page: what every function takes, returns, promises and can touch, without
the bodies.

## Break it

Delete ` uses {io}` from `greet` in `main.tato`. The function still prints, but its signature no longer
says so:

```sh
tato check main.tato    # error[E0301] effect-not-declared
tato fix main.tato --grant io # applied 1 edit(s) to main.tato
```

Now let a finished tot go back to work. Add this line to `machine Tot`, above the `never`:

```
  on nudge: Done -> Thinking
```

```sh
tato check main.tato    # `never Done ~> Thinking` is violated by the path Done --nudge--> Thinking
tato explain E0505      # E0505 never-violated
```

`tato fix` leaves that one alone, because only you know which line is wrong.

## Give it to an agent

`tato check main.tato --json` prints one diagnostic per line, with the fix attached when there is a
mechanical one. The whole language fits in the [tour](https://github.com/cargopete/tato#language-tour).

`tot` is not a keyword yet. Today a tot is a `machine` for what it may do next, plus functions whose
signatures say what they can touch. The keyword and model calls are on the
[roadmap](https://github.com/cargopete/tato/issues/15).
