# triage: a model call as an ordinary extern

`classify` is an `extern fn` with the `model` effect. Nothing in the language knows it is a model: a host answers it,
and the host is the only part that talks to one.

```sh
# offline, no key: answers come from the journal
tato eval examples/triage/triage.tato --replay examples/triage/replies.ndjson

# live: any OpenAI-compatible chat endpoint
TATO_MODEL_URL=... TATO_MODEL_KEY=... TATO_MODEL_NAME=... \
  tato eval examples/triage/triage.tato --host "python3 examples/triage/host.py" --record my-replies.ndjson
```

- `triage.tato`: the types, `classify`, a `rule` that keeps `handle_*` functions off the `model` effect, and an
  `eval` of ten cases that has to reach 80%.
- `host.py`: the adapter. It reads the endpoint, key and model name from the environment, sends the request's
  `returns` schema in the prompt, and adds `error` on a retry. It has no tests: nothing in CI has a key.
- `replies.ndjson`: a journal recorded with `--record` from a stand-in host with canned answers, **not** from a real
  model. It has one wrong answer (case 4, so the score is 90%) and one reply that does not decode (case 5, answered
  properly on the second attempt), so that the replay shows both. Record your own with the second command above.
