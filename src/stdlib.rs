//! Built-in modules shared by the checker, documentation and README.
use crate::check::Ty::{self, *};
use serde::Serialize;

pub(crate) struct Binding {
    pub args: Vec<Ty>,
    pub ret: Ty,
    pub effects: &'static [&'static str],
    doc: &'static str,
    example: &'static str,
}

// Capture the Rust doc comments as data so the binary needs no source files.
macro_rules! bindings {
    ($(#[doc = $doc:literal] #[doc = $example:literal] $name:literal ($($arg:expr),*) -> $ret:expr, [$($effect:literal),*];)*) => {
        pub const HOST: &[&str] = &[$($name),*];

        pub(crate) fn lookup(name: &str) -> std::option::Option<Binding> {
            match name {
                $($name => Some(Binding {
                    args: vec![$($arg),*], ret: $ret, effects: &[$($effect),*],
                    doc: $doc.trim(), example: $example.trim(),
                }),)*
                _ => None,
            }
        }
    };
}

bindings! {
    /// Print a value followed by a newline.
    /// io.print("hello")
    "io.print"(Unknown) -> Unit, ["io"];
    /// Stub that prints the proposed POST and returns Ok without sending a request.
    /// assert(is_ok(net.post("https://example.invalid", "hello")))
    "net.post"(Text, Unknown) -> Result(Box::new(Unit), Box::new(Text)), ["net"];
    /// Read whole Unix seconds, or zero before the epoch.
    /// assert(time.now() >= 0)
    "time.now"() -> Int, ["time"];
    /// Count the elements in a list.
    /// assert(list.len([1, 2]) == 2)
    "list.len"(List(Box::new(Unknown))) -> Int, [];
    /// Look up a zero-based index, returning None for negative or out-of-range indices.
    /// assert(list.get([7], 0) == Some(7))
    "list.get"(List(Box::new(Unknown)), Int) -> Option(Box::new(Unknown)), [];
    /// Return a new list with one element appended.
    /// assert(list.push([1], 2) == [1, 2])
    "list.push"(List(Box::new(Unknown)), Unknown) -> List(Box::new(Unknown)), [];
    /// Format an integer in decimal.
    /// assert(text.from_int(42) == "42")
    "text.from_int"(Int) -> Text, [];
    /// Count Unicode scalar values, not bytes.
    /// assert(text.len("é") == 1)
    "text.len"(Text) -> Int, [];
}

#[derive(Serialize)]
pub struct Entry {
    pub name: &'static str,
    pub signature: String,
    pub effects: &'static [&'static str],
    pub doc: &'static str,
    pub example: &'static str,
}

pub fn index() -> Vec<Entry> {
    HOST.iter()
        .map(|&name| {
            let Binding { args, ret, effects, doc, example } = lookup(name).unwrap();
            let args = args.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
            // The checker's inference holes stand for the same element type in list calls.
            let signature = format!("({args}) -> {ret}");
            let signature = if name.starts_with("list.") { signature.replace('_', "T") } else { signature };
            Entry { name, signature: format!("{name}{signature}"), effects, doc, example }
        })
        .collect()
}

pub fn markdown() -> String {
    let mut table = String::from("| Signature | Effects | Description |\n|---|---|---|\n");
    for entry in index() {
        let effects = if entry.effects.is_empty() { "pure".into() } else { entry.effects.join(", ") };
        table.push_str(&format!("| `{}` | {} | {} |\n", entry.signature, effects, entry.doc));
    }
    table
}
