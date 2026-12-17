# Journals: record and replay at the effect boundary

Every call to an effectful host binding goes through one function in the interpreter. `--record` writes each of those calls to a journal, and `--replay` serves the results from one, so that a run which reads the clock or posts to the network can be tested and reproduced exactly.

```
tato run main.tato --record j.ndjson     # run for real, write the journal
tato run main.tato --replay j.ndjson     # same stdout and exit code, no clock, no network
```

`--record <file>` and `--replay <file>` work with `tato run`, `tato test` and `tato call`. Both together is a usage error (exit 2), as is a journal that cannot be read or written, or that is not a journal. With `tato test`, one journal covers every test block, in order.

## What is journaled

The effect calls: `net.post` and `time.now`. These are the bindings that have an effect (`uses {net}`, `uses {time}`). `io.print` is not journaled and prints as usual under `--replay`; the list and text built-ins are pure. Under `--replay` `net.post` still shows its stub line, which is printed from the arguments of the call.

`--record` replaces the file. Each line is flushed as it is written, so a program that stops half way leaves a usable journal.

## Format (version 1)

NDJSON: one JSON value per line. Line 1 is the header; every other line is one entry, in call order.

```ndjson
{"tato_journal":1}
{"args":[],"call":"time.now","result":1797514949,"seq":0}
{"args":["https://hooks.example/a","hello"],"call":"net.post","result":{"Ok":null},"seq":1}
```

| field | meaning |
|---|---|
| `tato_journal` | the format version, in the header. This tato reads and writes `1`. |
| `seq` | the number of the call, from 0, with no gaps |
| `call` | the binding: `net.post` or `time.now` |
| `args` | the arguments, in the JSON encoding of `tato schema` (see `tato explain E0703`) |
| `result` | the result in the same encoding: an Int for `time.now`, `{"Ok":null}` or `{"Err":"..."}` for `net.post` |

Keys are written in alphabetical order. The JSON Schema for a line is [journal.schema.json](journal.schema.json); the example above is checked against it by the tests.

## Replaying

At each call, `--replay` compares the binding and the arguments with the entry at that sequence number. If they are equal it returns the recorded result without calling the host or the clock. If they differ, or the journal has no entry left, the run stops with [E0408](explain/E0408.md) (exit 1):

```
error[E0408] journal-mismatch: journal mismatch at seq 1: recorded: net.post("https://hooks.example/a", "hello"), attempted: net.post("https://hooks.example/a", "bye")
```

A journal that was cut short fails the same way at the first call it has no entry for: `recorded: nothing`. Entries the program does not reach are not an error.
