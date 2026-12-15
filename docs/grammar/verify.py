# /// script
# requires-python = ">=3.10"
# dependencies = ["xgrammar", "llguidance"]
# ///
"""Runs the exported grammars in the engines inference servers use, over every .tato file in the repo and damaged copies.

    uv run docs/grammar/verify.py

Each engine must accept a file that parses (`tato check` reports no E01xx) and reject any other. Damage also makes texts
that parse but are spaced as no export would write them, so what parses there must be accepted with its tokens on lines
of their own.
"""

import json
import random
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import llguidance
import xgrammar
from xgrammar.testing import _is_grammar_accept_string as xgrammar_accepts

ROOT = Path(__file__).resolve().parents[2]
TATO = ROOT / "target/release/tato"
COPIES = 20


def export(fmt):
    return subprocess.run([TATO, "grammar", fmt], check=True, capture_output=True, text=True).stdout


def parses(src):
    with tempfile.NamedTemporaryFile("w", suffix=".tato") as f:
        f.write(src)
        f.flush()
        run = subprocess.run([TATO, "check", "--json", f.name], capture_output=True, text=True)
    assert run.returncode in (0, 1), run.stderr
    return not any(json.loads(line).get("code", "").startswith("E01") for line in run.stdout.splitlines())


def respaced(src):
    tokens = re.findall(r'"(?:[^"\\\n]|\\.)*"|///[^\n]*|\d+|\w+|[-=~]>|[=!<>]=|&&|\|\||[^\w\s]', src)
    return "\n".join(re.sub(r"^0+(?=\d)", "", t) for t in tokens)


def damaged(src, rng):
    words = re.findall(r"\w+|\s+|[^\w\s]", src)
    i = rng.randrange(len(words) - 1)
    match rng.randrange(6):
        case 0:
            del words[i]
        case 1:
            words.insert(i, words[i])
        case 2:
            words[i], words[i + 1] = words[i + 1], words[i]
        case 3:
            words[i] = rng.choice(words)
        case 4:
            words = words[: i + 1]
        case 5:
            words.insert(rng.choice([0, i, len(words)]), rng.choice([" ", "\n", "\n\t\n"]))
    return "".join(words)


class Bytes:
    """A tokenizer with one token per byte, so that acceptance does not depend on a model's vocabulary."""

    eos_token_id = 256
    bos_token_id = None
    tokens = [bytes([b]) for b in range(256)] + [b"<eos>"]
    special_token_ids = [256]

    def __call__(self, s):
        return list(s if isinstance(s, bytes) else s.encode())


def main():
    subprocess.run(["cargo", "build", "--release", "--quiet"], cwd=ROOT, check=True)
    gbnf = xgrammar.Grammar.from_ebnf(export("gbnf"))
    tagged = xgrammar.Grammar.from_structural_tag(json.loads(export("structural-tag")))
    lark = llguidance.LLMatcher.grammar_from_lark(export("lark"))
    tok = llguidance.LLTokenizer(llguidance.TokenizerWrapper(Bytes()), n_vocab=257)

    def llguidance_accepts(src):
        m = llguidance.LLMatcher(tok, lark)
        return m.consume_tokens(list(src.encode())) and m.is_accepting()

    engines = {
        "xgrammar (gbnf)": lambda s: xgrammar_accepts(gbnf, s),
        "xgrammar (structural tag)": lambda s: xgrammar_accepts(tagged, f"Here it is:\n```tato\n{s}```\nDone."),
        "llguidance (lark)": llguidance_accepts,
    }
    rng = random.Random(1)
    files = [p.read_text() for d in ("examples", "tests") for p in sorted((ROOT / d).rglob("*.tato"))]
    copies = {damaged(src, rng) for src in files for _ in range(COPIES)}
    copies = sorted(t for t in copies if t.strip())
    wrong = 0
    for kind, texts, ask in ("files", files, str), ("damaged copies", copies, respaced):
        want = [parses(t) for t in texts]
        for name, accepts in engines.items():
            for t, ok in zip(texts, want):
                if not ok and accepts(t) or ok and not accepts(ask(t)):
                    wrong += 1
                    print(f"{name}: parser {ok}, engine {not ok}: {t!r}")
            print(f"{name}: {sum(want)} valid and {len(want) - sum(want)} invalid {kind} checked")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
