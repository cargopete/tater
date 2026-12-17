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

fn favourites_from(tracks: List<Track>, i: Int, kept: List<Track>) -> List<Track> {
  match list.get(tracks, i) {
    Some(track) => {
      let next = if is_favourite(track) { list.push(kept, track) } else { kept };
      favourites_from(tracks, i + 1, next)
    },
    None => kept
  }
}

fn favourites(tracks: List<Track>) -> List<Track> {
  favourites_from(tracks, 0, [])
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
  `Option<T>`, `Result<T, E>`, `List<T>`, and your own records and sum types, which may be recursive.
  No floats, no type parameters of your own. Variant payloads are positional, and a variant name can be
  used only once in a file.
- **Names.** Functions, parameters, fields and `let` names are snake_case; types and variants are
  UpperCamelCase. Reserved words: `type fn uses requires ensures machine states initial final on never
  rule forbid effect in test let if else match true false`. Do not name anything `list`, `text`, `io`,
  `net` or `time`: that hides the built-ins.
- **Functions.** Every parameter and return type is written out. Items can be in any order. Functions are
  not values: no closures, no passing functions, no functions inside functions. No trailing comma in
  parameter or argument lists.
- **Blocks.** `{ let a = 1; let b: Int = a + 1; a * b }`: each `let` ends with `;`, and the block ends with
  an expression that has no `;`. There is no `return`, no assignment and no loop. Repeat by recursion, up
  to 10,000 calls deep.
- **`if`** always has an `else`, and `else if` chains work. `if` and `match` can be a `let` value, an argument, an arm or a block's
  result, but as an operand they need parentheses: `1 + (if a > b { a } else { b })`.
- **`match`** takes one-level patterns only: `Variant`, `Variant(x, _)`, `Some(x)`, `None`, `Ok(x)`,
  `Err(e)`, `_`. No literals, nested patterns, guards or `|`. Arms are separated by commas, also after a
  `{ ... }` arm, and must cover every variant. To look at two values, put a `match` inside an arm. Branch
  on `Int`, `Bool` and `Text` with `if`. A record literal in an `if` or `match` head needs parentheses.
- **Operators.** `+ - * /` on `Int`, where `/` rounds toward zero. There is no `%`: write `n - n / k * k`.
  `+` joins `Text`. `< <= > >=` compare `Int` only. `==` and `!=` compare any two values of one type,
  including lists and records. `&& || !` stop early. `r?` gives the `Ok` value or returns the `Err` from
  the function, whose error type must be the same.
- **Records** are built with every field written as `name: value`. There is no shorthand and no update
  syntax. Read a field with `track.title`.
- **Built-ins.** `[a, b]`, `[]`, `list.len(xs)`, `list.get(xs, i)` (an `Option`, `None` when
  `i` is out of range), `list.push(xs, x)` (a new list), `text.len(t)`, `text.from_int(n)`, `is_ok(r)`,
  `is_err(r)`. Use `list.sort(xs)` for ascending order or `list.sort_by_key(rows, "field")`
  for records. Lists also support concat, slice, set, reverse, contains, index_of, unique, take,
  drop, flatten, zip, enumerate, range, sum, min and max. `Map<K, V>` takes Int or Text keys.
  `map.put(map.empty(), k, v)` returns a new map and `map.get(m, k)` returns an option.
  `set.add(set.empty(), x)` builds a singleton `Set<T>`.
- **Comments.** Only `///` on the line above a `type` or `fn`. `//`, `/* */` and any comment inside a
  function are errors.
