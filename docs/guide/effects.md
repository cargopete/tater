## effects

Only io, net and time exist. Declare every effect a function can reach, including
through other functions. A function without `uses` is pure. Host net.post is a stub, not production networking. time.now returns Unix
time in seconds.

```tato
fn greet(name: Text) -> Unit uses {io} {
  io.print("hello " + name)
}
fn main() -> Unit uses {io} { greet("world") }
```

`tato run` calls parameterless main; a returned Err makes the run fail.
