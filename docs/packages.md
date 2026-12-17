# Packages

`tato new hello` creates a project with a `tato.toml`. A package consists of its manifest and one entry file. For example, an application that uses a nearby library and a Git library might have this manifest.

```toml
[package]
name = "hello"
version = "0.1.0"
entry = "main.tato"
effects = ["io"]

[dependencies]
pricing = { path = "../pricing" }
rounding = { git = "https://example.org/rounding.git", rev = "0123456789abcdef0123456789abcdef01234567" }
```

Replace the example URL and full commit ID with a reviewed revision. Each dependency needs its own manifest with a matching package name. Paths are relative to the declaring manifest. Git packages can depend on other Git packages. Only local packages may use path dependencies. Cycles and conflicting sources for the same name are errors.

1. Run `tato lock` to resolve the graph. Review and commit `tato.lock`. This is the only command that fetches Git data. It reads blobs from a temporary bare repository without a checkout or install scripts.
2. Run `tato build` to parse and check the whole program offline. Tato interprets the program, so this produces no executable. `tato check` performs the same checks.
3. Run `tato test` to check and execute all tests, or `tato run` to run `main`. These commands also accept a project directory. Passing a source file directly keeps the single-file workflow.

The JSON lock records the source, version and SHA-256 of each dependency's manifest and entry, including whitespace. Git entries include both files so a clean checkout can build offline. Keep path packages available on disk. A changed input fails verification until you explicitly run `tato lock` again. Projects without dependencies need no lock.

Effects default to an empty list. Each package must allow the effects its functions and tests use, and the root must allow them across the entire graph. The available effects are `io`, `net` and `time`. Functions still declare their own `uses` clauses.

Until modules land, all entries share one namespace. Call a dependency function directly, for example `price(3)`. Choose unique names for functions, types and tests. Rules apply across entries, and checker line numbers refer to the linked program in root-first dependency order.
