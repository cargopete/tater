"""Answers classify in triage.tato with a chat model. One JSON request per line in, one JSON reply per line out.

Environment (nothing is read from anywhere else, and nothing is printed that came from it):
  TATO_MODEL_URL   chat completions endpoint of an OpenAI-compatible server
  TATO_MODEL_KEY   its API key
  TATO_MODEL_NAME  the model to ask
"""
import json
import os
import sys
import urllib.request


def ask(call):
    """The request tato sends has `returns` (JSON Schema of the answer) and, on a retry, `error` (why the last
    answer did not decode)."""
    prompt = f"Call `{call['fn']}` with {json.dumps(call['args'])}. Answer with one JSON value matching this schema, and nothing else:\n{json.dumps(call['returns'])}"
    messages = [{"role": "user", "content": prompt}]
    if "error" in call:
        messages.append({"role": "user", "content": f"Your last answer was rejected: {call['error']}. Try again."})
    body = json.dumps({"model": os.environ["TATO_MODEL_NAME"], "messages": messages, "temperature": 0}).encode()
    req = urllib.request.Request(
        os.environ["TATO_MODEL_URL"],
        body,
        {"Content-Type": "application/json", "Authorization": "Bearer " + os.environ["TATO_MODEL_KEY"]},
    )
    with urllib.request.urlopen(req, timeout=25) as r:
        text = json.load(r)["choices"][0]["message"]["content"].strip()
    try:
        return json.loads(text)
    except ValueError:
        return text  # not JSON: tato decodes it, rejects it, and asks again


for line in sys.stdin:
    call = json.loads(line)
    try:
        reply = {"id": call["id"], "ok": ask(call)}
    except Exception as e:
        reply = {"id": call["id"], "err": f"{type(e).__name__}: {e}"}
    print(json.dumps(reply), flush=True)
