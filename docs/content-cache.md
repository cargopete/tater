# Content hashes and check cache

`tato hash file.tato` prints one SHA-256 digest and item name per line,
in source order. The v1 identity encodes the serde AST as JSON with documentation
removed and byte spans replaced by null. Whitespace never enters the AST.
The digest covers the version, root AST and its recursive component hash.
Component hashes cover sorted member ASTs and sorted dependency component hashes.
Recursive groups therefore have finite, order-independent identities.

Dependency lookup uses declared names, retaining all declarations for duplicate
names. V1 conservatively includes all types, machines and rules, and resolves function references through parameters, block bindings and match
patterns. Literals and local variables do not create function dependencies.
It does not yet alpha-normalise local names. This can invalidate extra bodies,
but cannot hide a dependency. Function body edits invalidate that function and
reachable callers; unrelated function identities remain unchanged.

Successful function body checks are stored in
`$TATO_CACHE_DIR/tato-check-v1/<digest>`, defaulting to the system temporary
directory's `tato-cache/tato-check-v1`. Each file is a JSON array of call sites:
`callee` (string), `user` (boolean), `effects` (string array), and `span`
with `start` and `end` both containing the index into the normalised AST's
span traversal. On reuse, indices resolve against the current AST, so diagnostics
use current byte offsets. Only clean body results are cached, never diagnostics.
Missing, malformed or unwritable entries fall back to checking. The cache is
trusted local build data, not an authenticated interchange format.

Parsing, declarations, tests, transitive effects and rules are still checked on
every invocation. Diagnostic repair trials bypass the cache, avoiding hashing
and disk access for speculative edits. Cache entries may be deleted freely. Changes to AST encoding,
name resolution, builtins or checking semantics require a VERSION bump.
No compiled machine code is stored yet.

The under-10% incremental-check target for the 100k-line corpus is not measured
or claimed. Parsing, hashing and global validation still scale with file size.
