//! Stable diagnostic codes. A code never changes meaning; every code has an explain page.

pub struct Code {
    pub code: &'static str,
    pub slug: &'static str,
    pub text: &'static str,
}

macro_rules! codes {
    ($( $code:literal $slug:literal $text:literal ;)*) => {
        pub const CODES: &[Code] = &[ $( Code { code: $code, slug: $slug, text: $text } ),* ];
    };
}

codes! {
"E0101" "unexpected-token" "The parser expected one thing and found another. The message names both.\n\nFix: compare with the grammar in README.md. Common causes: a missing `}` or `)`, a `,` between match arms that is missing, or a keyword used as a name.\n\nExample:\n    fn f() -> Int { 1 +  }   // E0101: expected an expression, found `}`\n    fn f() -> Int { 1 + 2 }";
"E0102" "unterminated-string" "A string literal has no closing `\"` before the end of the line. Strings cannot span lines; use `\\n`.\n\nExample:\n    io.print(\"hello)   // E0102\n    io.print(\"hello\")";
"E0103" "unexpected-character" "The lexer met a character that is not part of tato (for example `@`, `#`, `%`) or an unknown escape in a string. Supported escapes: \\n \\t \\\" \\\\.";
"E0104" "line-comment" "tato has exactly one comment form: a `///` doc line directly above an item. `//` comments are rejected so that prose cannot drift away from the code it describes.\n\nFix: turn the comment into a `///` doc line on the item, or encode it as a contract, rule or test.\n\nExample:\n    // must be positive       // E0104\n    fn f(x: Int) -> Int requires x > 0 { x }";
"E0105" "int-too-large" "An integer literal does not fit in a signed 64-bit integer (max 9223372036854775807).";
"E0106" "bad-identifier-case" "Value names (functions, variables, fields, effects) are snake_case: `[a-z_][a-z0-9_]*`. Type, variant and state names are UpperCamelCase: `[A-Z][A-Za-z0-9]*`. The compiler enforces the split so one name has one spelling.\n\nExample:\n    fn totalPrice() -> Int { 1 }   // E0106\n    fn total_price() -> Int { 1 }";
"E0107" "dangling-doc" "A `///` doc line must sit directly above an item (`type`, `fn`, `tool`, `machine`, `rule`, `test`). A doc line at the end of the file documents nothing.";
"E0108" "block-missing-tail" "Every block ends with an expression, which is its value. A block that ends in `;` has no value.\n\nFix: remove the last `;`, or end the block with `()`.\n\nExample:\n    fn f() -> Unit uses {io} { io.print(\"x\"); }   // E0108\n    fn f() -> Unit uses {io} { io.print(\"x\") }";
"E0201" "type-mismatch" "An expression has a different type than the place it is used requires. tato has no implicit conversions, no `any` and no `null`.\n\nFix: change the expression or the annotation so both agree. Use `text.from_int(n)` to turn an Int into Text.\n\nExample:\n    fn f() -> Int { \"one\" }   // E0201: returns `Int`, body has type `Text`\n    fn f() -> Int { 1 }";
"E0202" "unknown-name" "A name, function, variant, machine event or host binding does not exist. Names are resolved exactly; there is no global scope beyond the file's items and the built-ins (assert, is_err, is_ok, todo, Ok, Err, Some, None, io.print, net.post, time.now, list.len, list.get, list.push, text.from_int, text.len).\n\nFix: check the spelling, or define the item.";
"E0203" "unknown-type" "A type name is not a built-in (Int, Bool, Text, Unit, Option<T>, Result<T, E>, List<T>) or a `type`/`machine` declared in this file, or it has the wrong number of type arguments. There are no user generics in v0.1.";
"E0204" "non-exhaustive-match" "A `match` must handle every variant of the scrutinee's sum type (user sums, machines, Option, Result). Matches on Int, Text, Bool or records need a `_` arm.\n\nThe attached fix is `suggested`, not `safe`: it adds the missing arms with `todo()` bodies, which crash at runtime until you replace them.\n\nExample:\n    match o { Some(x) => x }              // E0204: missing `None`\n    match o { Some(x) => x, None => 0 }";
"E0205" "wrong-arity" "A function, variant or built-in was called with the wrong number of arguments, or a variant that takes arguments was used without them.";
"E0206" "bad-record-field" "A record literal names a field the type does not have or misses one it does, or `.field` is used on a value without that field. Record literals must list every field exactly once.\n\nExample:\n    type Money = { cents: Int }\n    Money { cent: 1 }    // E0206\n    Money { cents: 1 }";
"E0207" "duplicate-definition" "A type, variant, machine state, function, parameter, field or test name is defined twice, or a function shadows a built-in. Every symbol has one definition so search is exact. Variant and state names are global, because patterns use them unqualified.";
"E0208" "bad-try" "`?` unwraps an `Ok` and returns early with an `Err`. It needs a `Result` operand, and the enclosing function must return `Result` with a compatible error type. `?` is allowed in `test` blocks (an `Err` fails the test) and forbidden in contracts.\n\nExample:\n    fn f() -> Int { g()? }                     // E0208\n    fn f() -> Result<Int, Text> { Ok(g()?) }";
"E0209" "bad-pattern" "A match pattern names a variant that does not belong to the scrutinee's type, or binds the wrong number of values.\n\nExample:\n    match r { Ok => 1, Err(e) => 0 }      // E0209: `Ok` binds 1 value\n    match r { Ok(_) => 1, Err(e) => 0 }";
"E0210" "missing-main" "`tato run` needs `fn main()` with no parameters. Its return type may be anything; if it returns `Err(e)` the run fails.";
"E0301" "effect-not-declared" "A function calls something that uses an effect (`io`, `net`, `time`) that the function does not declare in its `uses {...}` clause. Effects are checked transitively through signatures, so a signature tells a reviewer everything a function can do.\n\nThe attached fix is `safe`: it adds the effect to the signature and `tato fix` applies it. Exception: if a `forbid` rule bans that effect for this function, declaring it would only trade E0301 for E0601, so the fix is `suggested` and a note names the rule; remove the call instead.\n\nExample:\n    fn charge(c: Int) -> Result<Unit, Text> uses {net} { net.post(\"u\", c) }\n    fn checkout() -> Result<Unit, Text> { charge(1) }             // E0301\n    fn checkout() -> Result<Unit, Text> uses {net} { charge(1) }";
"E0302" "unknown-effect" "A `uses {...}` clause names an effect that does not exist. The effects are `io`, `net` and `time`.";
"E0401" "contract-not-bool" "A `requires` or `ensures` clause must have type `Bool`. In `ensures`, `result` names the return value.\n\nExample:\n    fn f(x: Int) -> Int requires x { x }       // E0401\n    fn f(x: Int) -> Int requires x > 0 { x }";
"E0402" "contract-has-effects" "Contracts must be effect-free: they may not call `io.print`, `net.post`, `time.now`, or any function that declares effects. A contract is a fact about values, and it must be safe to evaluate (or skip) at any time.";
"E0403" "requires-failed" "Runtime: a function was called with arguments that violate its `requires` clause. The note shows the call site and the argument values. This is the caller's bug.\n\nFix: validate input before the call, or relax the contract if it is wrong.";
"E0404" "ensures-failed" "Runtime: a function returned a value that violates its `ensures` clause. The note shows the arguments and `result`. This is the callee's bug.\n\nFix: correct the function body, or the contract if it is wrong.";
"E0405" "assertion-failed" "Runtime: `assert(cond)` evaluated `cond` to false. In `tato test`, this fails the test.";
"E0406" "runtime-error" "Runtime: integer overflow, division by zero, reaching `todo()`, recursion deeper than 10000 calls, or `main` returning `Err`. tato has no exceptions; these stop the program with a diagnostic and exit code 1.";
"E0407" "test-returned-err" "Runtime: a `test` block used `?` on an `Err`, which fails the test. The message shows the error value.";
"E0501" "unreachable-state" "A machine state cannot be reached from the `initial` state by any sequence of transitions. Either add a transition into it or delete it.\n\nExample:\n    machine M { states A, B, C initial A final B  on go: A -> B }   // E0501: C unreachable";
"E0502" "stuck-state" "A non-final machine state has no outgoing transition, so a value in that state is stuck forever. Mark the state `final` or add an `on` transition out of it.";
"E0503" "transition-from-final" "A transition leaves a state that is declared `final`. Final states are terminal by definition. Remove the transition or drop the state from `final`.";
"E0504" "duplicate-transition" "Two transitions handle the same event in the same state, so the machine would be non-deterministic. Keep one, or rename an event.";
"E0505" "never-violated" "A `never A ~> B` property says no sequence of transitions may lead from state A to state B. The checker found such a path with breadth-first search; the message prints it.\n\nFix: remove or redirect a transition on the printed path, or delete the property if it is wrong.\n\nExample:\n    on reopen: Cancelled -> Draft      // with `never Cancelled ~> Shipped`: E0505\n    // path Cancelled --reopen--> Draft --pay--> Paid --ship--> Shipped";
"E0506" "unknown-state" "A machine's `initial`, `final`, `on` or `never` line names a state that is not listed in `states`.";
"E0601" "forbidden-effect" "A project rule `rule \"name\": forbid effect E in \"glob\"` forbids effect E in every function whose name matches the glob (`*` any run of characters, `?` one character). This function has E directly (declared or via a host call) or transitively through a callee. The message says which.\n\nFix: move the effectful call out of the function (pass the data in instead), or rename the function if it does not belong under the rule.\n\nExample:\n    rule \"pricing stays pure\": forbid effect net in \"price_*\"\n    fn price_quote() -> Int uses {net} { ... }   // E0601";
"E0602" "rule-unknown-effect" "A `rule` names an effect that does not exist. The effects are `io`, `net` and `time`.";
"E0701" "tool-missing-doc" "A `tool` is exported to models and MCP clients, and its `///` doc becomes the `description` they read to decide when to call it. A tool without one is a tool nobody can choose correctly.\n\nFix: write a `///` line above the tool saying what it does and when to use it.\n\nExample:\n    tool lookup(id: Int) -> Text { \"x\" }              // E0701\n    /// Look up an order by id.\n    tool lookup(id: Int) -> Text { \"x\" }";
"E0702" "tool-type-not-encodable" "A type in a tool's signature has no unambiguous JSON form. Today that means `Option<Option<T>>` and `Option<Unit>`, anywhere in a parameter or the return type, including inside record fields and variant payloads: `None` encodes as null, and so would `Some(None)` or `Some(())`.\n\nFix: replace the inner `Option` with a sum type that names the cases.\n\nExample:\n    tool f(x: Option<Option<Int>>) -> Int { 0 }       // E0702\n    type Limit = Unlimited | Max(Int)\n    tool f(x: Option<Limit>) -> Int { 0 }";
"E0703" "tool-input-invalid" "Runtime: the JSON passed to a tool (for example by `tato call`) does not match the tool's parameter types. The message gives the JSON path of the first mismatch, such as `$.items[1].qty`.\n\nEncoding: Int, Bool and Text are themselves; Unit and `None` are null; `Some(x)` is x; records are objects with exactly their fields (an `Option` field may be omitted); lists are arrays; machine states and payload-free variants are strings; `V(x)` is {\"V\": x} and `V(x, y)` is {\"V\": [x, y]}; `Ok(x)`/`Err(e)` are {\"Ok\": x}/{\"Err\": e}. `tato schema` prints the exact JSON Schema.";
}

pub fn lookup(code: &str) -> Option<&'static Code> {
    CODES.iter().find(|c| c.code.eq_ignore_ascii_case(code))
}

pub fn slug(code: &str) -> &'static str {
    lookup(code).map(|c| c.slug).unwrap_or("unknown")
}

pub fn render(code: &str) -> Option<String> {
    lookup(code).map(|c| format!("{} {}\n\n{}\n", c.code, c.slug, c.text))
}
