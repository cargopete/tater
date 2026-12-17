# Rust interop: plugin ABI prototype

This note records the in-process plugin ABI implementation from #120. It is the
plugin-ABI option considered in #118; the full comparison of the four options in
#118 is still open.

## Surface

A tato program declares the functions it expects from a plugin as `extern fn`s.
The plugin is a Rust `cdylib` exporting a small versioned C ABI; the host checks
the plugin's manifest against the program's `extern` declarations when it loads
the library, then calls functions in process through a JSON-in/JSON-out entry
using the same encoding as `tool`s.

## C ABI (version 1)

The plugin exports these four symbols with C linkage:

| Symbol | Signature | Meaning |
| --- | --- | --- |
| `tato_plugin_abi_version` | `fn() -> u32` | ABI version the plugin was built against |
| `tato_plugin_manifest` | `fn() -> *const c_char` | NUL-terminated JSON manifest |
| `tato_plugin_call` | `fn(name: *const c_char, args: *const c_char) -> *mut c_char` | Call one function |
| `tato_plugin_free` | `fn(ptr: *mut c_char)` | Free a reply |

The manifest lists every exported function, its parameters and return type as
tato type syntax, and its effects:

```json
{
  "abi_version": 1,
  "functions": [
    {
      "name": "make_order",
      "params": [{"name": "id", "type": "Int"}, {"name": "total", "type": "Int"}],
      "ret": "Order",
      "effects": []
    }
  ]
}
```

`args` is a JSON object of named arguments in the `tool` encoding (records are
objects, lists arrays, `None` and `Unit` null, `Some(x)` is `x`, `V(x)` is
`{"V": x}`). A reply is a JSON object with exactly one of `ok` (the encoded
return value), `err` (a plugin error string), or `panic` (a panic message).
`tato_plugin_call` must not unwind: catch panics and return `panic`. If the
pointer comes back null the host reports that the plugin crashed/aborted.

## Load-time checks

`Plugin::load(path, decls)` checks, before calling any plugin function:

1. all four symbols exist (a missing symbol is a diagnostic naming the symbol);
2. `tato_plugin_abi_version()` equals the host's `ABI_VERSION` (1);
3. the manifest parses and its `abi_version` matches;
4. every `extern` declaration has a manifest entry with the same name, parameter
   names and types, return type and effect set, and the manifest exports no
   function the program did not declare.

A version mismatch names both versions, for example:

```text
plugin `orders.so` was built for ABI version 2, but this tato expects ABI version 1
```

A manifest mismatch lists each difference and returns an error; the library is
closed without calling it. None of these checks panics.

## Runtime errors

Every failure names the extern and is returned as a `PluginError` that converts
to the `E0707` diagnostic:

- `err` reply: "plugin call to extern `make_order` failed: ..."
- panic: "plugin call to extern `boom` panicked: ..."; the plugin stays loaded
  and later calls still work
- wrong return type: the reply is decoded with `schema::Types`, so the error
  carries the JSON path (for example `$.ok.total: expected Int`)
- null reply: reported as a crash of the plugin while calling that extern

A hard segmentation fault or `abort()` inside native plugin code still ends the
host process: it cannot be contained in process. That is the trade-off of the
plugin-ABI option against the host-process (#86) and Wasm (#34) paths; a plugin
that wants a recoverable crash must catch it at the ABI boundary.

## Encoding check

`tests/plugin.rs` builds the fixture `tests/fixtures/plugin.rs` with `rustc
--crate-type=cdylib` and runs it in process. The fixture returns an `Order`
record containing a list and a sum-type variant; the test decodes it with the
extern's declared type and checks that encoding it equals the interpreter's
encoding of the same record through a `tool` call.

## Benchmark

Measured with `cargo bench --bench plugin` (release, median of 5 runs) on
Debian 13 x86_64, 32 cores, rustc 1.100.0. Both paths call `double(21)` and
encode/decode JSON; the host path keeps one child process alive (the JSON-lines
protocol from #86) and pays one pipe write, one pipe read and two flushes per
call.

| Path | ns/call | calls/s |
| --- | ---: | ---: |
| In-process plugin (`tato_plugin_call`) | 474.8 | 2,106,343 |
| Host process (persistent JSON lines) | 5,374.2 | 186,073 |
| Speed-up | 11.3x | |

Both numbers include JSON formatting/parsing in Rust; the in-process figure is
dominated by JSON and `CString` allocation, not the call itself, so a binary
encoding could reduce it further.
