# /// script
# requires-python = ">=3.10"
# ///
"""Has a model write tato with and without the grammar, or repair it with and without fixes, and counts what the compiler
says about the results.

    uv run docs/measure.py --model coder.gguf --out samples.jsonl             # write programs, then report
    uv run docs/measure.py --model coder.gguf --repair --out repairs.jsonl    # repair tests/fixeval, one attempt each
    uv run docs/measure.py --command "COMMAND" --repair --out repairs.jsonl   # the same with any command that reads a prompt
    uv run docs/measure.py --out samples.jsonl                                # report on recorded samples

--model needs llama-server (llama.cpp) on PATH, and nothing leaves the machine. What a --command does is its own affair.
"""

import argparse
import json
import re
import shlex
import subprocess
import tempfile
import time
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from functools import partial
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TATO = ROOT / "target/release/tato"
PORT = 8177

TASKS = {
    "clamp": "a function that clamps an Int between a lower and an upper bound, with contracts",
    "sum_list": "a function that sums a List<Int>",
    "max_list": "a function that returns the largest element of a List<Int> as an Option<Int>",
    "count_even": "a function that counts the even numbers in a List<Int>",
    "fizzbuzz": "a function that returns the FizzBuzz Text for an Int, and a main that prints 1 to 15",
    "reverse": "a function that reverses a List<Int>",
    "factorial": "a factorial function with contracts",
    "gcd": "a function that computes the greatest common divisor of two Ints",
    "is_prime": "a function that tells whether an Int is prime",
    "shapes": "a Shape sum type (circle, rectangle, square) and a function for its area",
    "expr_tree": "a sum type for arithmetic expressions and a function that evaluates one",
    "safe_divide": "a division function that returns a Result and never divides by zero",
    "index_of": "a function that finds the index of an Int in a List<Int> as an Option<Int>",
    "withdraw": "a bank account record and a withdraw function that fails when funds are short",
    "traffic_light": "a state machine for a traffic light that can be switched off, and a test that drives it",
    "order": "a state machine for an order that may never ship after it is cancelled, with tests",
    "door": "a state machine for a door that can be locked only when closed, with tests",
    "post_total": "a function that posts an order total to a URL, and a pure function that computes the total",
    "log_list": "a function that prints every element of a List<Text>",
    "pure_rule": "pricing functions and a rule that keeps them free of network access",
    "join": "a function that joins a List<Text> with a separator",
    "binary_search": "a binary search over a sorted List<Int>",
    "merge": "a function that merges two sorted List<Int> values",
    "replay": "a function that folds a list of events over a counter",
    "default": "a function that returns the value in an Option<Int> or a default",
    "grade": "a function that maps a score from 0 to 100 to a letter grade",
    "stopwatch": "a function that returns the seconds since a start time, using the clock",
    "inventory": "an inventory record and a function that removes stock or reports how much is missing",
    "retry": "a function that posts to a URL and tries again a limited number of times",
    "temperature": "a sum type for temperatures in Celsius or Fahrenheit and a function that converts to Celsius",
}

# The fixes were worked out on programs for the tasks above. These were for seeing how they do on others.
SECOND = {
    "power": "a function that raises an Int to a non-negative power, with contracts",
    "average": "a function that returns the average of a List<Int>, or None when it is empty",
    "contains": "a function that tells whether a List<Text> contains a given Text",
    "fibonacci": "a function that returns the nth Fibonacci number",
    "digits_sum": "a function that sums the decimal digits of an Int",
    "collatz": "a function that counts the Collatz steps from an Int down to 1",
    "range": "a function that builds the List<Int> from one bound to another",
    "last": "a function that returns the last element of a List<Text> as an Option<Text>",
    "partition": "functions that split a List<Int> into the elements below and above a pivot",
    "lcm": "a function that computes the least common multiple of two Ints",
    "leap_year": "a function that tells whether a year is a leap year, with tests",
    "change": "a function that tells how many coins make up an amount, largest first",
    "vector": "a record for a 2D point and functions to add and scale points",
    "payment": "a sum type for payment methods (card, cash, transfer) and a function that returns the fee for each",
    "linked_list": "a recursive sum type for a linked list of Ints and a function that computes its length",
    "login": "a function that checks a user name and a password and returns a Result with a reason",
    "transfer": "a function that moves money between two account records and fails when funds are short",
    "ticket": "a state machine for a support ticket that may never reopen after it is archived, with tests",
    "elevator": "a state machine for an elevator with doors that never moves with the doors open",
    "download": "a state machine for a download that can be paused, resumed and cancelled, and a test that drives it",
    "subscription": "a state machine for a subscription with a trial, active and expired state, and a test",
    "report": "a function that prints a one-line summary of an order record",
    "countdown": "a function that prints the numbers from n down to 1",
    "deadline": "a function that tells whether a deadline has passed, using the clock",
    "notify": "a function that posts a message to every URL in a List<Text>",
    "tax_rule": "tax functions and a rule that keeps them free of input and output",
    "discount": "a function that applies a percentage discount to a price, with contracts and tests",
    "lookup": "a list of key and value records and a function that finds the value for a key",
    "scores": "a function that returns the name of the player with the highest score in a list of records",
    "parse_command": "a function that turns a Text command into a sum type, or an Err for an unknown one",
}

# And what those showed was mended, so these again are new to the fixes.
THIRD = {
    "absolute": "a function that returns the absolute value of an Int, with contracts",
    "sort": "an insertion sort for a List<Int>",
    "positives": "a function that keeps the positive numbers of a List<Int>",
    "pairwise": "a function that adds two List<Int> values element by element",
    "repeat": "a function that repeats a Text a given number of times",
    "count_word": "a function that counts how often a Text occurs in a List<Text>",
    "perfect": "a function that tells whether an Int is a perfect number",
    "binary": "a function that turns a non-negative Int into its binary digits as a List<Int>",
    "interest": "a function that computes compound interest in cents over a number of years",
    "triangle": "a function that sorts a triangle into a sum type by the lengths of its sides",
    "weekday": "a sum type for the days of the week and a function that returns the next day",
    "stack": "a stack of Ints kept in a List<Int>, with push, pop and peek",
    "tree_depth": "a recursive sum type for a binary tree of Ints and a function that computes its depth",
    "json_value": "a sum type for JSON values and a function that counts the numbers in one",
    "matrix": "a record for a 2 by 2 matrix and functions to add and multiply two of them",
    "cart": "a shopping cart of records with a price and a quantity and a function for the total",
    "loan": "a loan record and a function that takes a repayment, with contracts",
    "age": "a function that checks that an age is between 0 and 150 and returns a Result with a reason",
    "chain": "two functions that return a Result and a third that calls both and passes failures on",
    "invoice": "a state machine for an invoice that may never be paid after it is voided, with tests",
    "turnstile": "a state machine for a turnstile that takes a coin and lets one person through, with tests",
    "job": "a state machine for a background job that can fail and be retried, and a test that drives it",
    "session": "a state machine for a user session that can time out and never wakes up again, with tests",
    "vending": "a state machine for a vending machine and a function that returns the change",
    "heartbeat": "a function that posts the current time to a URL and returns a Result",
    "table": "a function that prints the multiplication table of an Int from 1 to 10",
    "elapsed": "a function that prints how many seconds are left until a deadline, using the clock",
    "audit": "functions that format an audit line and print it, and a rule that keeps the formatting pure",
    "adults": "a function that counts the adults in a list of person records",
    "shipping": "a function that returns the shipping cost for a weight and a country, with contracts and tests",
}

SETS = {1: TASKS, 2: SECOND, 3: THIRD}


def guide():
    """The README's language tour, as an agent would be given it, and one whole program."""
    readme = (ROOT / "README.md").read_text()
    tour = readme[readme.index("**Types.**") : readme.index("## Diagnostics")]
    shop = (ROOT / "examples/shop.tato").read_text()
    return (
        "You write tato, a small typed language. Answer with one complete tato program and nothing else.\n\n"
        f"{tour}\nA complete program:\n\n```tato\n{shop}```\n"
    )


def writing(tasks, seeds):
    gbnf = subprocess.run([TATO, "grammar", "gbnf"], check=True, capture_output=True, text=True).stdout
    for seed in range(seeds):
        for name, task in tasks.items():
            ask = {"system": guide(), "user": f"Write {task}.", "temperature": 0.7, "seed": seed}
            yield name, seed, "free", ask
            yield name, seed, "grammar", {**ask, "grammar": gbnf}


def repairing():
    """Every broken program in tests/fixeval with `tato check --json`, as it is and without its fixes. No word on tato itself."""
    for path in sorted((ROOT / "tests/fixeval").glob("*.tato")):
        if path.name.endswith(".fixed.tato"):
            continue
        src = path.read_text()
        full = check(src)
        bare = [{k: v for k, v in d.items() if k != "fixes"} for d in full]
        for condition, diags in (("with fixes", full), ("without", bare)):
            said = "\n".join(json.dumps(d, ensure_ascii=False) for d in diags)
            yield path.stem, 0, condition, {
                "system": "You repair programs in tato, a small typed language. Answer with the whole corrected program and nothing else.",
                "user": f"```tato\n{src}```\n\n`tato check --json` says:\n\n```json\n{said}\n```\n",
                "temperature": 0,
                "seed": 0,
            }


def program(reply):
    fence = re.search(r"```\w*\n(.*?)(```|\Z)", reply, re.S)
    return fence.group(1) if fence else reply


def ask_command(command, system, user, **_):
    run = subprocess.run(shlex.split(command), input=f"{system}\n\n{user}", capture_output=True, text=True)
    assert run.returncode == 0, run.stdout + run.stderr
    return {"program": program(run.stdout), "finished": True}


def ask_server(tokens, system, user, grammar=None, **options):
    body = {
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
        "max_tokens": tokens,
        "cache_prompt": True,
        **options,
    }
    if grammar:
        body["grammar"] = grammar
    req = urllib.request.Request(
        f"http://127.0.0.1:{PORT}/v1/chat/completions", json.dumps(body).encode(), {"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(req, timeout=600) as r:
        choice = json.load(r)["choices"][0]
    return {"program": program(choice["message"]["content"]), "finished": choice["finish_reason"] == "stop"}


@contextmanager
def llama_server(model):
    server = subprocess.Popen(
        ["llama-server", "-m", model, "--port", str(PORT), "-c", "32768", "-np", "4", "-ngl", "99", "--log-disable"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    try:
        for _ in range(240):
            try:
                urllib.request.urlopen(f"http://127.0.0.1:{PORT}/health", timeout=1)
                break
            except OSError:
                time.sleep(0.5)
        yield
    finally:
        server.terminate()


def record(model, out, jobs, ask):
    def run(job):
        name, seed, condition, question = job
        return {"model": model, "task": name, "seed": seed, "condition": condition, **ask(**question)}

    with ThreadPoolExecutor(4) as pool, open(out, "w") as f:
        for rec in pool.map(run, jobs):
            f.write(json.dumps(rec) + "\n")
            f.flush()


def check(program):
    with tempfile.NamedTemporaryFile("w", suffix=".tato") as f:
        f.write(program)
        f.flush()
        p = subprocess.run([TATO, "check", "--json", f.name], capture_output=True, text=True)
    # A crash says nothing either, and must not pass for a clean program.
    assert p.returncode in (0, 1), p.stderr
    return [d for d in map(json.loads, p.stdout.splitlines()) if "code" in d]


def gutted(rec):
    """Does a repair lack an item that the expected one has? An empty file has no errors either."""
    item = re.compile(r'^\s*(?:fn|type|machine|rule|test)\s+(\w+|"[^"\n]*")', re.M)
    expected = ROOT / "tests/fixeval" / f"{rec['task']}.fixed.tato"
    return expected.exists() and not set(item.findall(expected.read_text())) <= set(item.findall(rec["program"]))


def report(path):
    recs = [json.loads(line) for line in open(path)]
    for condition in dict.fromkeys(r["condition"] for r in recs):
        rs = [r for r in recs if r["condition"] == condition]
        done = [r for r in rs if r["finished"]]
        found = [[d["code"] for d in check(r["program"])] for r in done]
        syntax = sum(any(c.startswith("E01") for c in cs) for cs in found)
        clean = [r for r, cs in zip(done, found) if not cs]
        holes, lost = sum("todo()" in r["program"] for r in clean), sum(map(gutted, clean))
        print(f"{condition}: {len(done)} finished of {len(rs)}, {syntax} with syntax errors, {len(clean)} clean")
        print(f"    of the clean ones {holes} have a todo() and {lost} lack an item or name it otherwise")


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--model", help="a GGUF file")
    p.add_argument("--command", help="reads a prompt on stdin and prints the reply; for --repair only, as it knows no grammar")
    p.add_argument("--out", default="samples.jsonl")
    p.add_argument("--set", type=int, choices=SETS, default=1, help="which set of tasks to use")
    p.add_argument("--repair", action="store_true", help="repair tests/fixeval instead of writing programs")
    p.add_argument("--seeds", type=int, default=2)
    p.add_argument("--tokens", type=int, default=900)
    a = p.parse_args()
    if a.command and not a.repair:
        p.error("--command needs --repair")
    subprocess.run(["cargo", "build", "--release", "--quiet"], cwd=ROOT, check=True)
    jobs = repairing() if a.repair else writing(SETS[a.set], a.seeds)
    if a.command:
        record(a.command, a.out, jobs, partial(ask_command, a.command))
    elif a.model:
        with llama_server(a.model):
            record(Path(a.model).stem, a.out, jobs, partial(ask_server, a.tokens))
    report(a.out)
