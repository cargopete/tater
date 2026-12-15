# /// script
# requires-python = ">=3.10"
# dependencies = ["xgrammar", "llguidance"]
# ///
"""Runs the exported grammars in the engines inference servers use, over every .tato file in the repo.

    uv run docs/grammar/verify.py

A file that parses (`tato check` reports no E01xx) must be accepted by each engine, any other rejected.
"""

import json
import subprocess
import sys
from pathlib import Path

import llguidance
import xgrammar
from xgrammar.testing import _is_grammar_accept_string as xgrammar_accepts

ROOT = Path(__file__).resolve().parents[2]
TATO = ROOT / "target/release/tato"


def export(fmt):
    return subprocess.run([TATO, "grammar", fmt], check=True, capture_output=True, text=True).stdout


def parses(path):
    out = subprocess.run([TATO, "check", "--json", path], capture_output=True, text=True).stdout
    codes = [json.loads(line).get("code", "") for line in out.splitlines()]
    return not any(c.startswith("E01") for c in codes)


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
    files = sorted(p for d in ("examples", "tests") for p in (ROOT / d).rglob("*.tato"))
    wrong = 0
    for name, accepts in engines.items():
        valid = invalid = 0
        for p in files:
            want = parses(p)
            got = bool(accepts(p.read_text()))
            valid, invalid = valid + want, invalid + (not want)
            if got != want:
                wrong += 1
                print(f"{name}: {p.relative_to(ROOT)}: parser {want}, engine {got}")
        print(f"{name}: {valid} valid and {invalid} invalid files checked")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main())
