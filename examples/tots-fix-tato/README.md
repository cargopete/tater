# Tots fix tato

Run from a checkout, with Rust installed:

```sh
examples/tots-fix-tato/run.sh
```

The fixer repairs `examples/raft/broken_demo.tato` and
`examples/nuthatch/broken_demo.tato` in scratch files, leaving the originals intact.
It checks the source, applies safe compiler fixes, then asks a model for edits
and checks again, stopping after at most eight model rounds.
Typed checker diagnostics determine the feedback codes; compiler messages and
the source are the model's feedback. Contracts, rules and tests are locked.

Offline is the default: no key or model command is needed. The committed mock
transcripts are shared with the existing demo in
`../demos/fix-loop/{raft-demo,nuthatch-demo}.json`.
Every check runs now; only model replies are replayed, without recorded delays.
The output reports check iterations, model rounds and wall time per file.
Measured offline here: Raft 3 checks / 1 model round / 0.020 s;
Nuthatch 3 checks / 1 model round / 0.005 s.
Wall time excludes compilation. A first build needs Cargo dependencies available.

For a live model, install Claude Code and jq, authenticate, then run:

```sh
TATO_TOT_CMD=examples/demos/common/claude.sh examples/tots-fix-tato/run.sh --live
```

Alternatively set `TATO_TOT_CMD` to a command reading the prompt on stdin and
writing edits on stdout in the format in `../demos/fix-loop/task.md`.
Live calls use your model account. Their timing and convergence are measured
by the same loop, not guaranteed by the offline transcript.
