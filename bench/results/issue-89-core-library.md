# Core library and iteration: source size

Measured with `python3 bench/tools/sizes.py`. Counts include every byte in each
`bench/authoring/tasks/*/solution.*` file, including comments and whitespace.
Non-blank lines contain at least one non-whitespace character. All 40 references
are included; the other languages are unchanged.

| Language | Before bytes | After bytes | Before non-blank lines | After non-blank lines |
| --- | ---: | ---: | ---: | ---: |
| tato | 43,759 | 34,251 | 1,306 | 979 |
| Python | 24,711 | 24,711 | 600 | 600 |
| TypeScript | 27,263 | 27,263 | 689 | 689 |
| Rust | 26,711 | 26,711 | 710 | 710 |

The tato/Python byte ratio fell from 1.771 to 1.386. This is a 21.7% reduction
in tato source, but **does not meet issue #89's 1.2 ratio acceptance criterion**.
The script reports the measurement without disguising this remaining gap.
Reference interfaces and tests were preserved. Sort implementations were replaced
with `list.sort`; list traversals use folds, slicing or concatenation, and the
unifier and route finder use maps. Recursive algorithms that still benefit from
recursion remain recursive. Sources were not minified to meet the threshold.

## Iteration spelling

Compared three spellings against the 48 fold headers in the rewritten reference
solutions. Each uses the actual item name, collection expression and accumulator
name. `initial` and `body` are constant placeholders because those expressions do
not change between spellings. Counts are UTF-8 bytes over the 48 expressions:

| Candidate | Bytes |
| --- | ---: |
| `fold x in xs from acc = initial { body }` | 2,247 |
| `fold (x, acc = initial) in xs { body }` | 2,151 |
| `fold xs with x, acc = initial { body }` | 2,151 |

Chose the first spelling. Its additional two bytes per expression separate the
collection, initial accumulator and body with familiar words and match the
issue's proposed form. The 96-byte cost across this corpus is small relative to
the savings from removing traversal helpers. This is a source-size comparison,
not a model-token or authoring-success experiment.

## Validation

`check_references(tools, load_tasks(), ["tato"], out)` returned an empty failure
list: all 40 tato references passed both the checker and hidden cases.
The primer contains 655 words. The size script has tests for UTF-8 byte counts,
non-blank lines and missing-language input; CI runs both tests and the report.
