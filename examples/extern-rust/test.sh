#!/bin/sh
# Run from the repository root with a tato binary that supports --host.
set -eu
tato=${TATO:-target/debug/tato}
host=target/debug/examples/extern-rust
cargo build --locked --example extern-rust
dir=$(mktemp -d target/extern-rust.XXXXXX)
trap 'rm -rf "$dir"' EXIT
"$host" --declarations > "$dir/declarations"
sed -e "/^@declarations@$/r $dir/declarations" -e "/^@declarations@$/d" examples/extern-rust/main.tato.in > "$dir/main.tato"
"$tato" check "$dir/main.tato"
"$tato" run "$dir/main.tato" --host "$host" > "$dir/output"
printf 'Hello, Ada!\n42\n' > "$dir/expected"
cmp "$dir/expected" "$dir/output"

sed 's/-> Text uses/-> Int uses/; s/io.print(greet("Ada"))/io.print(text.from_int(greet("Ada")))/' "$dir/main.tato" > "$dir/bad.tato"
"$tato" check "$dir/bad.tato"
if "$tato" run "$dir/bad.tato" --host "$host" > "$dir/error" 2>&1; then
    echo "expected a return type error" >&2
    exit 1
fi
grep E0706 "$dir/error"
