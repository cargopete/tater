# cli

Run `printf 'one\ntwo\n' | tato run main.tato -- --prefix '> ' --code 7`.
Each line gets a prefix and the process exits with status 7.
Use `--quiet` to consume input without printing. Run `tato test main.tato` to test flag parsing.
