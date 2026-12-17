# The tato grammar

[`tato.ebnf`](tato.ebnf) is the whole syntax of tato v0.1, tokens and whitespace included. It is the file to read, and the
only one to edit. `tato grammar <format>` derives the others from it, for servers that can hold a model to a grammar:

| File | Format | Tried with |
|---|---|---|
| `tato.gbnf` | GBNF | llama.cpp, XGrammar |
| `tato.lark` | Lark | llguidance |
| `tato.structural-tag.json` | XGrammar structural tag: tato in a ` ```tato ` block, anything around it | XGrammar |

With `llama-server -m model.gguf --port 8080` running, and the README to teach the model the language:

```sh
jq -n --rawfile g docs/grammar/tato.gbnf --rawfile readme README.md '{
  messages: [{role: "system", content: $readme}, {role: "user", content: "Write a tato program that ..."}],
  grammar: $g, max_tokens: 1000
}' | curl -s localhost:8080/v1/chat/completions -H 'Content-Type: application/json' -d @-
```

## What it promises

Whatever the grammar allows, the parser accepts, so a reply that was held to it has no E01xx. That is all: names, types,
effects, contracts, machines and waiver validity are still for the checker to judge. A waiver prefixes its `fn` or
`tool` with `allow "rule name" because "reason" until YYYY-MM-DD`; calendar validity and expiry are semantic checks. And it holds for whole replies. One that was cut off
by a token limit is the beginning of a program, so check `finish_reason`. Do set a limit: a model held to a language it
hardly knows may not find an end by itself.

The other way round, every program can be written, but not in every layout. The exports allow one space or up to three
line breaks and an indent between tokens, put each item on a line of its own, and have no leading zeros. A model that may
write blanks without end sometimes does.

Where the choice is the server's, prefer the structural tag. A model that likes to explain itself can then do so outside
the block, instead of looking for a way to do it in tato.

## How it stays true

The parser is written by hand and knows nothing of these files. `cargo test --test grammar` reads the GBNF back with an
engine that shares no code with the derivation, and fails when the two differ:

- on any program in the repo, valid or broken, and on thousands of mutated ones;
- on which tokens may come next, at every point of a program;
- on programs generated from the grammar, which all have to parse;
- on the keywords and operators of the lexer, which all have to be in the grammar;
- on the exports here, which have to be current.

It also fails when there are more than a few ways to read a text so far. llama.cpp follows them all, one character at a
time, and while the grammar let every block be read in two ways, thirteen blocks inside each other took it 40 seconds.

No test there reads Lark, only that its rules are those of the GBNF. `uv run docs/grammar/verify.py` puts every program in
the repo and some 7,000 damaged copies through XGrammar and llguidance themselves.

To change the syntax, change `src/parser.rs` and `tato.ebnf`, then run `UPDATE_GOLDEN=1 cargo test --test grammar`.

## What it does for a model

Qwen2.5-Coder 7B Instruct, Q4_K_M, in llama.cpp 0.8.0, given the language tour from the README and one example program. Three sets
of 30 tasks, four seeds each, at most 900 tokens a reply:

| | Replies | Finished | With syntax errors | Clean at once |
|---|---|---|---|---|
| Free | 360 | 359 | 268 | 59 |
| Held to the grammar | 360 | 275 | 0 | 67 |

The 85 that did not finish mostly repeat themselves until the limit: a small model that may not write what it had in mind
does not always find its way to an end. `docs/measure.py` runs this again, for `--set 1`, `2` and `3` with `--seeds 4`.
