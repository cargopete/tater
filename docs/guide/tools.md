## tools

A tool is a callable function exported as JSON Schema and over MCP. Its required
`///` documentation tells a model when to call it. Tool parameters are named JSON
object fields. Use `tato schema` for the precise encoding.

```tato
/// Add two integers.
tool add(a: Int, b: Int) -> Int { a + b }
```
