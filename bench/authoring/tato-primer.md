# tato in one page

tato is a small, statically checked, expression-based language. Everything you can use is on this page.

```tato
type Rating = Unrated | Stars(Int)

type Track = { title: Text, seconds: Int, rating: Rating }

/// Worth playing: rated four stars or more.
fn is_favourite(track: Track) -> Bool {
  match track.rating {
    Stars(stars) => stars >= 4,
    Unrated => false
  }
}

fn favourites(tracks: List<Track>) -> List<Track> {
  fold track in tracks from kept = [] {
    if is_favourite(track) { list.push(kept, track) } else { kept }
  }
}

fn rename(track: Track, title: Text) -> Result<Track, Text> {
  if text.len(title) == 0 {
    Err("a track needs a title")
  } else {
    Ok(Track { title: title, seconds: track.seconds, rating: track.rating })
  }
}

fn promote(track: Track, title: Text) -> Result<Track, Text> {
  let renamed = rename(track, title)?;
  Ok(Track { title: renamed.title + "!", seconds: renamed.seconds, rating: Stars(5) })
}
```

- **Types.** `Int` (64-bit, overflow stops the program), `Bool`, `Text`, `Unit` (its value is `()`),
  `Option<T>`, `Result<T, E>`, `List<T>`, `Map<K, V>` (Int or Text keys), and your own records and sum types, which may be recursive.
  No floats, no type parameters of your own. Variant payloads are positional, and a variant name can be
  used only once in a file.
- **Names.** Functions, parameters, fields and `let` names are snake_case; types and variants are
  UpperCamelCase. Reserved words: `type fn uses requires ensures machine states initial final on never
  rule forbid effect in test let if else match fold from true false`. Do not name anything `list`, `text`, `io`,
  `map`, `net` or `time`: that hides the built-ins.
- **Functions.** Every parameter and return type is written out. Items can be in any order. Functions are
  not values: no closures, no passing functions, no functions inside functions. No trailing comma in
  parameter or argument lists.
- **Blocks.** `{ let a = 1; let b: Int = a + 1; a * b }`: each `let` ends with `;`, and the block ends with
  an expression that has no `;`. There is no `return` or assignment. Iterate with `fold x in xs from acc = initial { next_acc }`;
  the result is the final accumulator. Recursion supports up to 10,000 calls.
- **`if`** always has an `else`, and `else if` chains work. `if` and `match` can be a `let` value, an argument, an arm or a block's
  result, but as an operand they need parentheses: `1 + (if a > b { a } else { b })`.
- **`match`** takes one-level patterns only: `Variant`, `Variant(x, _)`, `Some(x)`, `None`, `Ok(x)`,
  `Err(e)`, `_`. No literals, nested patterns, guards or `|`. Arms are separated by commas, also after a
  `{ ... }` arm, and must cover every variant. To look at two values, put a `match` inside an arm. Branch
  on `Int`, `Bool` and `Text` with `if`. A record literal in an `if` or `match` head needs parentheses.
- **Operators.** `+ - * / %` on `Int`; division rounds toward zero and remainder follows the dividend.
  `+` joins `Text`. `< <= > >=` compare `Int` only. `==` and `!=` compare any two values of one type,
  including lists and records. `&& || !` stop early. `r?` gives the `Ok` value or returns the `Err` from
  the function, whose error type must be the same.
- **Records** are built with every field written as `name: value`. There is no shorthand and no update
  syntax. Read a field with `track.title`.
- **Pure built-ins.** `[a, b]`, `[]`, `list.len(xs)`, `list.get(xs, i)` (Option), `list.push(xs, x)`,
  `list.concat(a, b)`, `list.slice(xs, start, end)`, `list.set(xs, i, x)` (Option), `list.sort(xs)`
  (Int or Text). `text.len(t)`, `text.from_int(n)`, `text.slice(t, start, end)`, `text.find(t, part)`
  (Option<Int>), `text.split(t, sep)`, `text.to_int(t)` (Option<Int>). `map.empty()`, `map.get(m, k)`
  (Option), `map.put(m, k, v)`, `map.remove(m, k)`, `map.keys(m)`. Updates return new collections.
  `is_ok(r)` and `is_err(r)` inspect Results.
- **Comments.** Only `///` on the line above a `type` or `fn`. `//`, `/* */` and any comment inside a
  function are errors.
