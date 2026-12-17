# Reading a tato program

```sh
tato ast examples/raft/raft.tato --json
tato ast examples/raft/raft.tato --json --typed
```

Both commands write one [JSON document](ast.schema.json) to stdout. Omit
`--json` for indentation. Check `ast_version` before reading the tree.
Version 1 uses the same half-open spans as diagnostics. Each endpoint has a
zero-based UTF-8 `byte` offset and one-based `line` and `col` (Unicode scalars).

Walk `children` starting at `Program`. Every node has a `kind`, a `span`
and a `children` array, empty for leaves. Expressions carry `expression: true`.
Names, literal values and operators use `name`, `value` and `operator`.
Documentation lines live in `doc`. Child order follows these conventions.

| Parent | Children |
| --- | --- |
| Fn, Tool | Parameters, return TypeRef, optional Uses, Requires and Ensures clauses, body |
| Type | Record parameters or sum variants |
| Machine | States, initial state, finals, transitions and never rules |
| Block | Statements followed by the tail expression |
| Let | Optional TypeRef followed by initializer |
| Call | Callee followed by arguments |
| Record | Values in the same order as the names in `fields` |
| If | Condition, then branch, else branch |
| Match | Scrutinee followed by arms, each containing a pattern and body |
| Ctor | No children. Pattern names are in `bindings` |

With `--typed`, every expression has a `type` string. The checker prints
`_` for an inference hole, including unresolved types in broken programs.
Callees show the signature at the call site. A qualified namespace uses its
name as its type. Calls carry an `effects` array of declared or host effects,
empty for pure calls. Name references have a `definition` pointing to the
declaration span (the containing pattern for bindings, the return annotation
for `result`), `"builtin"` or `null` for unresolved names. Record literals
carry a parallel `field_definitions` array for the names in `fields`.

Syntax errors produce `Error` nodes with a diagnostic code and message and
exit status 1. Parsing resumes at the next declaration. A lexical error ends
the token stream, preserving preceding complete items. Type errors alone
do not prevent export. Use `tato check` for full diagnostics.

For wire changes, bump `AST_VERSION`, update the schema and add a new
`tests/ast/vN` directory. Preserve earlier versions. The fixed typed fixture
is independent of edits to the example programs.
