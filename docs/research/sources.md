# Where tato's next features come from

tato is not the only attempt at a language that agents write and people check. This page goes through the others, and through the people whose ideas tato builds on, and turns what they know into features. Each idea comes with its source, why it matters to an agent, and what tato does about it.

tato is inspired by [Lauren Tan (@poteto)](https://x.com/poteto) and independent of her work. The others here are credited in the same way, and none of them is affiliated with tato.

Everything was read on 15 December 2026. Quotes are exact. Each statement about tato today was tested on `main` at `4e7a482`. No other compiler was installed or run, so what is said about them comes from their own pages, and so do the numbers. In the tables, an issue number marks something planned. Anything without one already works.

## In short

The reading produced 35 issues. Each one starts from something that goes wrong in tato today, or that it cannot do yet. The [tracker](https://github.com/cargopete/tato/issues/15) lists them all.

Start with these five. None of them waits for another issue.

| Issue | Why it comes first |
|---|---|
| [#68] A dropped `Result` is an error | A call can fail, be ignored, and still check clean |
| [#41] A `rule` that matches nothing is an error | Renaming a function can switch off the rule that guards it, without a word |
| [#70] Hidden characters in source are an error | A doc line can carry orders that an agent reads and a person cannot see |
| [#53] Swap an effect's handler in a test | A test cannot control the clock or the network, and fault runs ([#65]) wait for it |
| [#51] Laws in a file the tot cannot touch | A tot that can edit a contract can always get to green by deleting it |

The evidence also goes against one plan. [#22] looks for cheaper syntax, but the two measurements made on larger tasks found no clear link between shorter code and lower cost. What did help was tests. See [Measurements](#measurements).

## Lauren Tan (@poteto)

On 9 December she [said](https://x.com/poteto/status/2130810986537885779) that she is making a programming language, because "the language you choose is a form of agent harness". No design, syntax, name or date was public at the time of reading. What follows comes from what she says about working with agents, not from her language.

### Posts and talks

| Idea | Why it matters to an agent | In tato |
|---|---|---|
| [The language is a harness](https://x.com/poteto/status/2130810986537885779). Her diagram puts language designers above library maintainers above framework authors, each using the layer above | What the compiler enforces, no prompt has to ask for | A library ships its rules with its code ([#50]) |
| Unstructured text in a codebase ["is a liability"](https://x.com/poteto/status/2128593148456898836). Replace it with ["executable code, types, lints, and tests"](https://x.com/poteto/status/2128595523787431957) | Nothing fails when an agent skips a paragraph | Docs that run ([#39]), and a built-in guide with tested examples and a size limit ([#38]) |
| A correction you keep making should become better architecture, or else ["a lint rule or test so CI catches it"](https://x.com/poteto/status/2089067865098113024) | The next session does not remember the last correction | Rules a project writes for itself ([#20]) |
| ["turn every bug we've ever fixed into a property test"](https://x.com/poteto/status/2126754224843473374), and find the implicit invariants and "formally prove them or find counterexamples" | A fix without a test comes back | Pin a failed contract as a test ([#45]), try contracts on generated inputs ([#72]), prove them ([#62]) |
| Adversarial review is mostly a waste of tokens, and they are better spent on ["empirical combined with formal verification"](https://x.com/poteto/status/2117437607940681849) | A check gives the same answer every time, and a second opinion does not | Break the program on purpose ([#63]), and fail each effect call once ([#65]) |
| Formal methods show ["only that it matches the spec under certain assumptions"](https://x.com/poteto/status/2118416074601545968) | An agent reports "verified" and a person hears "correct" | List what is still taken on trust ([#44]) |
| Her [list of words to learn](https://x.com/poteto/status/2128224903812006072) ends with liveness, deadlock freedom, linearizability and "vacuously true" | A check that cannot fail looks the same as one that passed | A rule that matches nothing is an error ([#41]). `always A ~> B` says that a way out still exists ([#42]) |
| [Model your state machines](https://x.com/poteto/status/2119521036660314339) with a checker | State kept in scattered flags cannot be checked | `machine` is already part of the language. Liveness ([#42]) and statecharts ([#31]) extend it |
| Types should ["make illegal states unrepresentable"](https://x.com/poteto/status/2114626630429913383), from her notes on a talk by Yaron Minsky | In the same notes: "agents thrive on feedback, and types are one of the best kinds" | Opaque types with a checked constructor ([#47]) |
| [Comments are banned](https://x.com/poteto/status/2115644484226777581) in her codebase, apart from [links to an upstream issue and licences](https://x.com/poteto/status/2115664844863201667) | "agents love justifying their lazy hacks with comments, and before you know it the hack spreads everywhere" | `//` is already an error. A waiver carries a link and an end date ([#49]) |
| A quick fix ["may lead to that pattern being copied by the next agent"](https://x.com/poteto/status/2121646643124809848) | The nearest example wins | Waivers run out ([#49]), and code that does nothing is an error ([#69]) |
| [Two directories that may not import each other](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=370s), held apart by a check | A boundary that lives in a document is a suggestion | Modules, with `forbid use` between them ([#48]) |

### pstack

[pstack](https://github.com/cursor/plugins/tree/main/pstack) is her set of skills for coding agents, read at commit `7ec1994`. It is written as prose because it has to work in every language. A compiler can enforce a good part of it.

| Idea | Why it matters to an agent | In tato |
|---|---|---|
| ["A check that you have never seen fail proves nothing."](https://github.com/cursor/plugins/blob/main/pstack/skills/create-formal-verification-skill/SKILL.md) | Writing a test that passes is easy. Writing one that can fail is the job | `tato mutate` ([#63]), and rules that match nothing ([#41]) |
| ["Brand semantic primitives."](https://github.com/cursor/plugins/blob/main/pstack/skills/principle-type-system-discipline/SKILL.md) Two values that mean different things get two types | `transfer(from, to, amount)` with three `Int`s takes them in any order | Opaque types ([#47]) |
| ["Exceptions go on the offending line with a reason, an expiry date, and a human's approval."](https://github.com/cursor/plugins/blob/main/pstack/skills/correct/SKILL.md) | With no legal exception, the easy way out is to delete the rule | Waivers ([#49]) |
| ["Delete old ways and dead code an agent would copy."](https://github.com/cursor/plugins/blob/main/pstack/skills/correct/SKILL.md) | An agent cannot tell a leftover from a pattern | Arms that cannot match and unused names are errors ([#69]) |
| ["swallowed errors"](https://github.com/cursor/plugins/blob/main/pstack/skills/principle-fix-root-causes/SKILL.md) are one of "the usual ways to hide a bug" | An ignored failure leaves the next agent nothing to find | A dropped `Result` is an error ([#68]) |
| ["Instructions are not concurrency control"](https://github.com/cursor/plugins/blob/main/pstack/skills/principle-separate-before-serializing-shared-state/SKILL.md) | Two agents that were told to take turns still overwrite each other | An edit that fails if the code has moved ([#59]) |
| ["What if the previous run crashed at every possible point?"](https://github.com/cursor/plugins/blob/main/pstack/skills/principle-make-operations-idempotent/SKILL.md) | The retry is where the second charge comes from | Fault runs ([#65]), and contracts that count calls ([#71]) |
| Irreversible actions ["still require confirmation"](https://github.com/cursor/plugins/blob/main/pstack/skills/principle-never-block-on-the-human/SKILL.md) | An agent can be left alone with work that can be undone | Effects marked `idempotent` or `irreversible` ([#57]) |
| Anything that ["loosens a gate"](https://github.com/cursor/plugins/blob/main/pstack/skills/poteto-mode/playbooks/autopilot-full.md) needs a second signature, "because the owner is the one who wants green" | The riskiest line in a change can be a deleted check | `tato diff --deny looser` ([#52]) |
| [A picture of a proof](https://github.com/cursor/plugins/blob/main/pstack/skills/statechart/SKILL.md) may not hide a step that is unfinished | A summary that leaves out the gap is worse than no summary | `tato audit` ([#44]) |
| [Guard the context window](https://github.com/cursor/plugins/blob/main/pstack/skills/principle-guard-the-context-window/SKILL.md) | Reading a whole file to answer a small question crowds out the work | `tato query` ([#56]) |

## Armin Ronacher

[A Language For Agents](https://lucumr.pocoo.org/2026/2/9/a-language-for-agents/), from February, is the most useful single list of what agents need from a language that turned up. [A Language For Nobody](https://lucumr.pocoo.org/2026/12/13/a-language-for-nobody/), from 13 December, looks at what has been built since.

| Idea | Why it matters to an agent | In tato |
|---|---|---|
| Context without a language server | An agent skips a server it has to start first | `tato query` runs once and exits ([#56]) |
| Effect markers that a formatter adds, and `using time = time.fixed(...)` in a test | The error tells the agent what its test has to supply | The fix for E0301 already adds the effect. Handlers are next ([#53]) |
| A prefix on every line of a multi-line string, as in Zig | Read in slices, text looks like code | Text blocks ([#67]) |
| Trailing commas, and layouts that do not shift | Adding one element should change one line | Commas everywhere ([#40]), then `tato fmt` ([#55]) |
| Qualified names, with no aliases and no re-exports | Every agent has `grep` | Modules ([#48]) |
| No import cycles, and cached test results | Only what an edit can reach needs checking again | Modules ([#48]), and a test cache ([#61]) |
| Running code that fails its type checks "can gaslight the agent" | Two commands disagree, and the agent believes the wrong one | tato already refuses to run it |

## Blood

[Blood](https://blood-lang.org/) is made by Kit Langton at Anomaly. dax [says](https://x.com/thdxr/status/2131026380460540290) that a release will be out "this week or next". The compiler was not public on 15 December, so this comes from the site and [the announcement](https://x.com/kitlangton/status/2119137520529375499).

| Idea | Why it matters to an agent | In tato |
|---|---|---|
| One definition for each hash. "Blood caches checks and tests per function" | An edit to one function should cost one function | Content-addressed code ([#24]), and a test cache ([#61]) |
| A test can ["replace the filesystem or clock at compile time"](https://blood-lang.org/) | Nothing has to be mocked, and the code under test does not change | Handlers ([#53]) |
| A demo that fails each file operation in turn | Error paths get tested without anybody writing the tests | Fault runs ([#65]) |
| Semantic merging | Two agents in one file should not conflict over layout | `tato merge` ([#60]) |

Two more projects from the same company matter here. [tear](https://github.com/anomalyco/tear) makes a failing test as small as it can and replays it from a token ([#45], [#72]). [psychoscript](https://github.com/anomalyco/psychoscript) can suspend a running program, save it and resume it elsewhere, and repeats an interrupted host call only if the call is marked `idempotent` ([#57], [#7]).

## MoonBit

| Idea | Why it matters to an agent | In tato |
|---|---|---|
| [`moon ide`](https://github.com/moonbitlang/moonbit-docs/blob/main/next/toolchain/moonide/index.md) answers questions about a project from the shell, and renames things | Asking costs less than reading, and one command beats one edit for every use | `tato query` ([#56]) and `tato rename` ([#73]) |
| [Snapshot tests](https://github.com/moonbitlang/moonbit-docs/blob/main/next/language/tests.md), updated by `moon test --update` | Checking a value is quicker than working it out | `snapshot(x)` ([#54]) |
| [Code in the docs](https://github.com/moonbitlang/moonbit-docs/blob/main/next/language/docs.md) is checked | Agents copy examples, right or wrong | `tato test README.md` ([#39]) |
| [`declare`](https://github.com/moonbitlang/moonbit-docs/blob/main/next/language/fundamentals.md) gives a signature with no body | A signature with contracts is a task that can be handed over | Typed holes ([#46]) |
| [Task groups](https://github.com/moonbitlang/moonbit-docs/blob/main/next/language/async-experimental.md), so that ["orphan tasks cannot exist"](https://www.moonbitlang.com/blog/building-agents-moonbit) | A forgotten child goes on spending | Scoped tots ([#58]) |
| [`moon prove`](https://docs.moonbitlang.com/en/latest/language/verification.html) sends contracts to solvers, and marks what is only assumed | A proof covers the inputs nobody thought of | `tato prove` ([#62]) and `tato audit` ([#44]) |
| [Property tests](https://github.com/moonbitlang/moonbit-docs/blob/main/next/language/tests.md) with a fixed seed and shrinking | A failure has to happen again when it is run again | `tato fuzz` ([#72]) |

## Unison

| Idea | Why it matters to an agent | In tato |
|---|---|---|
| [A definition is its hash](https://www.unison-lang.org/docs/the-big-idea/), and a name only points at it | Agents that add different code cannot collide, and a rename breaks nobody | Content-addressed code ([#24]), and `tato rename` ([#73]) |
| [Test results are cached](https://www.unison-lang.org/docs/usage-topics/testing/), except for tests that do IO | Running the tests after every edit has to stay cheap | A test cache ([#61]) |
| [Handlers can be swapped](https://www.unison-lang.org/docs/fundamentals/abilities/) | The same code runs against the world or against a script | Handlers ([#53]) |
| [`update`](https://www.unison-lang.org/docs/usage-topics/workflow-how-tos/update-code/) opens every dependent that an edit affects, direct or not, when it cannot carry the change through by itself | The agent gets a list of work, not a surprise | `tato diff` lists the callers ([#52]). `tato edit --dry-run` lists what would break ([#59]) |
| [An MCP server](https://www.unison-lang.org/docs/usage-topics/mcp-setup/) that finds dependents and searches by type | Which function turns a `Text` into an `Order` is a question with an exact answer | `tato query` ([#56]), later over `tato mcp serve` ([#3]) |
| [Merging by definition](https://www.unison-lang.org/docs/tooling/merge-tool-support/) | Lines are the wrong unit when several agents work at once | `tato merge` ([#60]) |
| [Transcripts](https://www.unison-lang.org/docs/tooling/transcripts/), which are documents that run | Docs go stale unless something fails | `tato test README.md` ([#39]) |

## Roc

| Idea | Why it matters to an agent | In tato |
|---|---|---|
| [The platform owns all input and output](https://www.roc-lang.org/docs/stable/langref/platforms/) | Code can do only what its host hands it | Wasm components ([#34]) |
| [A formatter with no options](https://www.roc-lang.org/friendly) | There is nothing to configure and nothing to argue about | `tato fmt` ([#55]) |
| [Plans](https://www.roc-lang.org/friendly) for snapshot tests, simulated I/O and "reproduction replays", which are tests made from a recorded run | The bug report is already a test | [#54], [#53], [#45], and the journal in [#7] |
| [A goal for builds](https://www.roc-lang.org/fast): almost always under one second, and ideally about 100 milliseconds | A slow check is a check that an agent runs less often | Compile-speed benchmark ([#23]) and hot reload ([#26]) |

## Lean 4

| Idea | Why it matters to an agent | In tato |
|---|---|---|
| [`#print axioms`](https://lean-lang.org/doc/reference/latest/ValidatingProofs/) shows what a proof rests on, including an unfinished proof in something it depends on | A gap three calls away is still a gap | `tato audit` ([#44]) |
| [comparator](https://lean-lang.org/doc/reference/latest/ValidatingProofs/) checks an untrusted solution against a statement written in a trusted place. The manual counts "un-reviewed AI-generated proofs and programs" as malicious | Whoever writes the solution should not be able to edit the question | Laws ([#51]) |
| [The goal at a gap](https://lean-lang.org/doc/reference/latest/Tactic-Proofs/Reading-Proof-States/) shows what is known and what is needed | That is all the context the next step needs | Typed holes ([#46]) |

## The "language for agents" thread

On 26 November Mark Kretschmann (mark_k) [asked](https://x.com/mark_k/status/2126057290935488553) for "a new programming language specifically for AI agents": "Strictly typed, many compiler checks, but also with a fast compiler, unlike Rust." The post had 2,262 likes and 742 replies when it was read. Most replies need a login to see. These are the ones that could be found.

- **Those checks are why Rust is slow.** This reply, from mycoliza, was seen only in search results. The one profile that turned up says otherwise, for a simpler language: Odin's author [found](https://x.com/TheGingerBill/status/1611051200970952719) that 90% of a build went to LLVM and the linker, while the front end took about 500 ms for 150,000 lines. That supports two plans: measure checking and code generation separately ([#23]), and start with Cranelift, not LLVM ([#25]).
- **Go further than Rust.** Mark's answer, also seen only in search results, is that such a language could do more, with formal verification as the example ([#62]).
- **Use one that exists.** Scott Hanselman's whole reply was ["c#"](https://x.com/shanselman/status/2126377018866762161). It is the strongest objection here: models already know C#. tato-bench ([#21]) has to answer it with numbers.

A month earlier Matt Pocock [wished for](https://x.com/mattpocockuk/status/2114407583167705279) a language "As fast as Rust", with "As little design space as Go" and "the strictest type/verification system ever written". Lauren Tan [quoted the post](https://x.com/poteto/status/2114608724312752550), but the three goals are Pocock's, not hers. For tato, the second one means a single layout ([#55]) and a grammar small enough to constrain a model with ([#18]).

## Other languages made for agents

| Source | Idea | In tato |
|---|---|---|
| [Bend 2](https://github.com/bendlang/bend/blob/main/guide/GUIDE.md) (Victor Taelin) | `LAWS.bend`: "the human writes it, the AI does not touch it" | Laws ([#51]) |
| | `?name` prints the goal, and `bend guide` prints the manual | Typed holes ([#46]), and `tato guide` ([#38]) |
| [Vera](https://github.com/aallan/vera) (Alasdair Allan) | A contract is proven, or checked at run time, or reported as neither | `tato prove` ([#62]) |
| | A precondition that can never hold is refused, "so a contradiction proves nothing" | [#62], and rules that match nothing ([#41]) |
| | The text of a database query has to be written in the source | `literal` parameters ([#43]), with Python's [`LiteralString`](https://peps.python.org/pep-0675/) as earlier work |
| | `vera test` makes inputs from contracts | `tato fuzz` ([#72]) |
| | A recursive function says what gets smaller, or that it may not end | `decreases` ([#64]) |
| | [An edit can be tried](https://github.com/aallan/vera/blob/main/LSP_SERVER.md) before it is applied | `tato edit --dry-run` ([#59]) |
| | A no-break space between tokens is refused by name | Hidden characters ([#70]) |
| [Truss](https://github.com/finiteloop/truss) (Bret Taylor) | [A contract can count calls](https://github.com/finiteloop/truss/blob/main/docs/language/10-proving-a-contract.md#count-direct-calls-in-a-proof) | `ensures calls(net.post) <= 1` ([#71]) |
| | `test --affected` | A test cache ([#61]) |
| [zerolang](https://github.com/vercel-labs/zerolang) (Vercel Labs) | An edit names the bytes it expects to find, and a stale one "fails without side effects" | `tato edit` ([#59]) |
| [AILANG](https://github.com/sunholo-data/ailang) | `ailang prompt` prints the language for a model | `tato guide` ([#38]) |
| [BAML](https://github.com/BoundaryML/baml) | "The filesystem describes the modules/namespaces" | Modules ([#48]) |

## Measurements

Two people tested the claims that languages like this one make.

The claim that terse languages are cheaper comes from a widely cited comparison in which C needed 2.6 times the tokens of Clojure, and J fewer still. [Dan Luu](https://danluu.com/pl-tokens/) points out that its problems came from Rosetta Code and averaged 109 tokens in Clojure, and had agents write a Zstd decoder and a version of Pandoc in many languages instead. There, neither dense syntax nor dynamic typing had a strong effect on success or on cost. Less popular languages tended to do worse and to cost more, though the link was weak to moderate. Luu also shows how a second comparison went wrong: one agent pointed a broken path at its own program, and every later test of that path ran that program, whatever language it was meant to test.

[Fabio Akita](https://akitaonrails.com/en/2026/10/11/are-there-better-languages-for-programming-with-llms/) ran 112 attempts at one task, in seven languages with four models, and calls it a small sample. The result: "concise language saved no tokens". Ruby used about as many as Rust with one model, and more than any other language with another. The audited attempts had "zero compilation-error repair cycles". With tests provided, the two weaker models went from 16 correct programs to 24, which Akita calls descriptive, not causal.

For tato this means:

- **Hold [#22] until the bench says otherwise.** Count the tokens, but do not change the syntax to save them until tato-bench shows the saving on tasks of a real size.
- **tato starts behind.** No model has seen it, and unpopular languages do worse. `tato guide` ([#38]) is the cheapest way to catch up, and its effect can be measured.
- **Spend on checks.** The gain in Akita's data came from tests. That is the direction of [#72], [#65] and [#63].
- **[#21] needs a fresh environment for each attempt**, as well as the hidden tests it already plans, and a written guess at the result before the first run.

## What this adds to issues that already exist

- **[#7] Durable tots.** The journal of a run is also a bug report: Roc plans to turn a recorded run into a test. psychoscript gives a repeated call the same key as the first one, so the service at the other end can recognise it.
- **[#19] Fix-its.** pstack wants a message to name "the file, type, or function to use instead". Vera gives each [diagnostic](https://github.com/aallan/vera#errors-are-instructions) a reason and a link into its specification as well as a fix.
- **[#20] Lints and guards.** A new rule in old code needs a way in: pstack would "fail only when a change adds more". A rule's fix can also move callers off a function that is being replaced. And `require call` in front of an `irreversible` effect ([#57]) is an approval step with no new syntax.
- **[#23] Compile speed.** Measure a working session as well as one command. [Charlie Marsh](https://x.com/charliermarsh/status/2112711413873377293) reports that an incremental check "can get like 30x faster" while real sessions gain 30 to 40%.
- **[#24] Content-addressed code.** Share the store between worktrees, because that is how several agents work on one repo. [Forge](https://x.com/zeroxtlt/status/2129259504483119604) claims builds that are 42 times faster that way.
- **[#29] `verify` blocks.** It needs the input generator from [#72], and should make a failing input small before a tot sees it.
- **[#35] Self-hosting.** Ronacher's reason why agents can already build languages is that "there are plenty of oracles around". The Rust checker would be the oracle for a checker written in tato.

## Read and turned down

- **Running code that fails its checks.** Roc allows it, and Ronacher warns against it. tato keeps refusing, and `todo()` is the one gap it allows.
- **Variables without names.** Vera writes `@Int.0` for the nearest `Int`. That removes bad names, and also removes the thing an agent greps for.
- **Machine code as the source.** A zerolang program is x86-64 in hex. People audit tato by its shape, so there has to be one.
- **Code in a database.** Unison stores definitions there. Agents, editors and git work on files, so tato keeps the text and puts the hashes in a cache beside it ([#24]).
- **A contract on every function.** Vera requires one, so a function with nothing to promise says `requires(true) ensures(true)`. tato keeps contracts optional and tests whether they bite ([#63]).
- **Macros.** Agents struggle with them, according to Ronacher, and code is cheap to write out.
- **A language server first.** It can come later, on top of `tato query` ([#56]).
- **Labelled arguments.** pstack says to [pass objects, not positions](https://github.com/cursor/plugins/blob/main/pstack/skills/typescript-best-practices/SKILL.md), so that the order cannot be wrong. Opaque types ([#47]) catch the same mistake in the type.
- **Line coverage.** A line that ran is not a line that was checked. Mutation ([#63]) asks the better question.
- **A proof language.** Bend and Lean need somebody to write the proof. `tato prove` ([#62]) asks a solver, and leaves the rest to run time.

## What could not be read

- Likes on X are private, reposts and full reply threads need a login, and the Nitter mirrors that were tried turned automated readers away. Two replies above were seen only in search results, and say so.
- Long posts are cut short by the public embeds they were read through. This affects the posts by Lauren Tan of 16 August, 26 October, 3, 5 and 14 November, and 3 December. Only what was visible is quoted.
- Her two-part guide to pstack is a pair of X articles, and only [the](https://x.com/poteto/status/2094457600259842065) [previews](https://x.com/poteto/status/2097732320606507506) could be read. The skills themselves were read in full in the repository.
- The detail from her AI Engineer talk comes from [an index of her talks](https://poteto.fyi/en/), and was not checked against the recording.
- John De Goes also wrote [about languages for agents](https://x.com/jdegoes/status/2126322477395562615). Only the opening could be read, so nothing here is based on it.

[#3]: https://github.com/cargopete/tato/issues/3
[#7]: https://github.com/cargopete/tato/issues/7
[#18]: https://github.com/cargopete/tato/issues/18
[#19]: https://github.com/cargopete/tato/issues/19
[#20]: https://github.com/cargopete/tato/issues/20
[#21]: https://github.com/cargopete/tato/issues/21
[#22]: https://github.com/cargopete/tato/issues/22
[#23]: https://github.com/cargopete/tato/issues/23
[#24]: https://github.com/cargopete/tato/issues/24
[#25]: https://github.com/cargopete/tato/issues/25
[#26]: https://github.com/cargopete/tato/issues/26
[#29]: https://github.com/cargopete/tato/issues/29
[#31]: https://github.com/cargopete/tato/issues/31
[#34]: https://github.com/cargopete/tato/issues/34
[#35]: https://github.com/cargopete/tato/issues/35
[#38]: https://github.com/cargopete/tato/issues/38
[#39]: https://github.com/cargopete/tato/issues/39
[#40]: https://github.com/cargopete/tato/issues/40
[#41]: https://github.com/cargopete/tato/issues/41
[#42]: https://github.com/cargopete/tato/issues/42
[#43]: https://github.com/cargopete/tato/issues/43
[#44]: https://github.com/cargopete/tato/issues/44
[#45]: https://github.com/cargopete/tato/issues/45
[#46]: https://github.com/cargopete/tato/issues/46
[#47]: https://github.com/cargopete/tato/issues/47
[#48]: https://github.com/cargopete/tato/issues/48
[#49]: https://github.com/cargopete/tato/issues/49
[#50]: https://github.com/cargopete/tato/issues/50
[#51]: https://github.com/cargopete/tato/issues/51
[#52]: https://github.com/cargopete/tato/issues/52
[#53]: https://github.com/cargopete/tato/issues/53
[#54]: https://github.com/cargopete/tato/issues/54
[#55]: https://github.com/cargopete/tato/issues/55
[#56]: https://github.com/cargopete/tato/issues/56
[#57]: https://github.com/cargopete/tato/issues/57
[#58]: https://github.com/cargopete/tato/issues/58
[#59]: https://github.com/cargopete/tato/issues/59
[#60]: https://github.com/cargopete/tato/issues/60
[#61]: https://github.com/cargopete/tato/issues/61
[#62]: https://github.com/cargopete/tato/issues/62
[#63]: https://github.com/cargopete/tato/issues/63
[#64]: https://github.com/cargopete/tato/issues/64
[#65]: https://github.com/cargopete/tato/issues/65
[#67]: https://github.com/cargopete/tato/issues/67
[#68]: https://github.com/cargopete/tato/issues/68
[#69]: https://github.com/cargopete/tato/issues/69
[#70]: https://github.com/cargopete/tato/issues/70
[#71]: https://github.com/cargopete/tato/issues/71
[#72]: https://github.com/cargopete/tato/issues/72
[#73]: https://github.com/cargopete/tato/issues/73
