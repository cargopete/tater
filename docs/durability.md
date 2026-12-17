# Durable runs, format 1

Use `tato run main.tato --journal run.jsonl` to create a journal,
`--replay run.jsonl` to replay it without executing host effects, or
`--resume run.jsonl` to replay its prefix and continue recording. Recording
refuses to overwrite a file. Only one process may own a journal.

The UTF-8 NDJSON header contains `version: 1` and the complete `source`.
Each subsequent line contains `call`, typed `args`, typed `result`, and
`output` lines. Values use serde's externally tagged enum representation.
Every record is synced before its result is returned or its output printed.
Replay checks call names and arguments, reports the first differing call
(1-based), and rejects missing or extra calls. Source and version must match.
Resume discards only an unterminated final record; malformed complete records
are errors.

A closed journal prefix is a checkpoint. Stop the process before copying it,
then copy the source and journal to another machine running a compatible tato
and use --resume. Interpreter state is reconstructed from the source and log;
there is no architecture-dependent stack image. Checkpoints grow with the
number of effects and recovery re-executes pure computation.

Output is the full reconstructed run, including the recorded prefix. Replace
the previous output when resuming rather than concatenating it. A crash between
an external effect and its journal sync can repeat that effect. Exactly-once
external writes require host-side idempotency; the current net.post is a stub.
Only language interpreter effects are covered: arbitrary Rust Tot callbacks
and scheduler mailboxes are not serialised. No 100-run kill rate or checkpoint
performance number has been measured.
