## commands

Run `tato guide` before writing code; `tato guide <topic>` prints one section.
Save a program as main.tato, then:

    tato check main.tato --json       diagnostics and fixes as NDJSON
    tato test main.tato               run test blocks with contracts
    tato run main.tato                run main with contracts
    tato explain E0301               explain a diagnostic offline
    tato fix main.tato --dry-run      preview safe repairs
    tato fix main.tato                apply safe repairs
    tato view main.tato               inspect signatures and constraints
    tato view main.tato --mermaid     render machine diagrams
    tato schema main.tato             export tool schemas
    tato call main.tato add '{"a":1,"b":2}'
    tato mcp serve main.tato          serve tools over stdin/stdout
    tato new hello-tot                scaffold a runnable project
    tato grammar ebnf                 print the grammar
    tato jit main.tato                inspect JIT support
    tato --version                    print compiler version

`run` and `test` accept --jit when built with the jit feature. Grammar formats:
ebnf, gbnf, lark, structural-tag. `fix --suggested` also applies guesses and holes;
review them. Exit codes: 0 success, 1 diagnostics or failed tests, 2 usage error.
