//! The grammar as data. `docs/grammar/tato.ebnf` is the only hand-written copy; the exports that inference
//! servers take for constrained decoding (GBNF, Lark, structural tag) are derived from it here.

use crate::lexer::{lex, KEYWORDS};
use std::collections::{BTreeMap, BTreeSet};

pub const EBNF: &str = include_str!("../docs/grammar/tato.ebnf");
pub const FORMATS: &[&str] = &["ebnf", "gbnf", "lark", "structural-tag"];

/// The grammar in one of `FORMATS`.
pub fn export(format: &str) -> Option<String> {
    Some(match format {
        "ebnf" => EBNF.to_string(),
        "gbnf" => gbnf(),
        "lark" => lark(),
        "structural-tag" => structural_tag(),
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// Literal text, unescaped.
    Lit(String),
    /// A rule (lowercase) or token (UPPERCASE).
    Ref(String),
    /// A character class, verbatim. Token rules only.
    Class(String),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    /// `x?`, `x*` or `x+`.
    Rep(Box<Node>, char),
}

pub type Rules = Vec<(String, Node)>;

/// The rules of `tato.ebnf` in file order.
pub fn rules() -> Rules {
    let toks = scan(EBNF);
    let starts: Vec<usize> = (1..toks.len()).filter(|&i| toks[i] == "::=").map(|i| i - 1).collect();
    let mut out = vec![];
    for (n, &s) in starts.iter().enumerate() {
        let body = &toks[s + 2..starts.get(n + 1).copied().unwrap_or(toks.len())];
        let mut pos = 0;
        let node = alt(body, &mut pos);
        assert_eq!(pos, body.len(), "tato.ebnf: cannot read rule `{}` past token {}", toks[s], pos);
        out.push((toks[s].clone(), node));
    }
    out
}

fn scan(src: &str) -> Vec<String> {
    let b = src.as_bytes();
    let (mut i, mut out) = (0, vec![]);
    while i < b.len() {
        let start = i;
        match b[i] {
            c if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'/' => {
                i += src[i..].find("*/").expect("tato.ebnf: unclosed comment") + 2;
                continue;
            }
            b':' => i += 3,
            q @ (b'"' | b'[') => {
                let close = if q == b'[' { b']' } else { b'"' };
                i += 1;
                while b[i] != close {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            c if c.is_ascii_alphabetic() => {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
            }
            _ => i += 1,
        }
        out.push(src[start..i].to_string());
    }
    out
}

fn alt(t: &[String], pos: &mut usize) -> Node {
    let mut alts = vec![seq(t, pos)];
    while t.get(*pos).is_some_and(|x| x == "|") {
        *pos += 1;
        alts.push(seq(t, pos));
    }
    if alts.len() == 1 {
        alts.remove(0)
    } else {
        Node::Alt(alts)
    }
}

fn seq(t: &[String], pos: &mut usize) -> Node {
    let mut items = vec![];
    while let Some(x) = t.get(*pos).filter(|x| *x != "|" && *x != ")") {
        *pos += 1;
        let mut node = match x.as_bytes()[0] {
            b'(' => {
                let inner = alt(t, pos);
                *pos += 1;
                inner
            }
            b'"' => Node::Lit(unescape(&x[1..x.len() - 1])),
            b'[' => Node::Class(x.clone()),
            _ => Node::Ref(x.clone()),
        };
        if let Some(r) = t.get(*pos).filter(|r| ["?", "*", "+"].contains(&r.as_str())) {
            *pos += 1;
            node = Node::Rep(Box::new(node), r.chars().next().unwrap());
        }
        items.push(node);
    }
    if items.len() == 1 {
        items.remove(0)
    } else {
        Node::Seq(items)
    }
}

fn unescape(s: &str) -> String {
    s.replace("\\n", "\n").replace("\\\"", "\"").replace("\\\\", "\\")
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

fn is_token(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
}

/// Every literal the syntax rules use: the keywords and the punctuation.
pub fn literals() -> BTreeSet<String> {
    fn walk(n: &Node, out: &mut BTreeSet<String>) {
        match n {
            Node::Lit(s) => {
                out.insert(s.clone());
            }
            Node::Seq(v) | Node::Alt(v) => v.iter().for_each(|n| walk(n, out)),
            Node::Rep(n, _) => walk(n, out),
            Node::Ref(_) | Node::Class(_) => {}
        }
    }
    let mut out = BTreeSet::new();
    rules().iter().filter(|(name, _)| !is_token(name)).for_each(|(_, n)| walk(n, &mut out));
    out
}

type Edge = BTreeSet<String>;

/// Which tokens a rule can start and end with. A token is represented by a sample of its text.
#[derive(Default)]
struct Edges {
    first: BTreeMap<String, Edge>,
    last: BTreeMap<String, Edge>,
}

impl Edges {
    fn new(rules: &Rules) -> Edges {
        let mut e = Edges::default();
        loop {
            let before: usize = e.first.values().chain(e.last.values()).map(|s| s.len()).sum();
            for (name, n) in rules.iter().filter(|(name, _)| !is_token(name)) {
                let (f, l) = (e.of(n, true).0, e.of(n, false).0);
                e.first.entry(name.clone()).or_default().extend(f);
                e.last.entry(name.clone()).or_default().extend(l);
            }
            if before == e.first.values().chain(e.last.values()).map(|s| s.len()).sum::<usize>() {
                return e;
            }
        }
    }

    /// The edge of a node, and whether the node can be empty.
    fn of(&self, n: &Node, first: bool) -> (Edge, bool) {
        match n {
            Node::Lit(s) => (Edge::from([s.clone()]), false),
            Node::Ref(r) if is_token(r) => (Edge::from([sample(r).to_string()]), false),
            Node::Ref(r) => (if first { &self.first } else { &self.last }.get(r).cloned().unwrap_or_default(), false),
            Node::Class(_) => unreachable!("character class outside a token rule"),
            Node::Rep(n, op) => (self.of(n, first).0, *op != '+'),
            Node::Alt(v) => v.iter().map(|n| self.of(n, first)).fold((Edge::new(), false), |(mut s, e), (t, f)| {
                s.extend(t);
                (s, e || f)
            }),
            Node::Seq(v) => {
                let mut out = Edge::new();
                let order: Vec<&Node> = if first { v.iter().collect() } else { v.iter().rev().collect() };
                for n in order {
                    let (s, empty) = self.of(n, first);
                    out.extend(s);
                    if !empty {
                        return (out, false);
                    }
                }
                (out, true)
            }
        }
    }
}

fn sample(token: &str) -> &'static str {
    match token {
        "IDENT" => "x",
        "UIDENT" => "X",
        "INT" => "0",
        "STRING" => "\"\"",
        "DOC" => "///\n",
        t => panic!("no sample for token {}", t),
    }
}

/// Must whitespace separate these two tokens? The lexer decides. Two words always get it, even `1` and `else`.
fn glued(l: &str, r: &str) -> bool {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    let split = matches!(lex(&format!("{}{}", l, r)), Ok(t) if t.len() == 3 && t[0].span.end == l.trim_end().len());
    !split || word(l.chars().last()) && word(r.chars().next())
}

/// GBNF, the form llama.cpp and XGrammar (vLLM, SGLang, TensorRT-LLM) take. Every string it derives parses.
///
/// Whitespace is bounded, as an unbounded `[ \n]*` lets a model emit blanks until it runs out of tokens.
pub fn gbnf() -> String {
    let rules = rules();
    let edges = Edges::new(&rules);
    let mut out = String::from("# Generated from docs/grammar/tato.ebnf by `tato grammar gbnf`. Do not edit.\n");
    out.push_str("root ::= ws item ( nl item )* ws\n");
    for (name, n) in rules.iter().filter(|(name, _)| name != "program") {
        let body = match name.as_str() {
            "IDENT" => ident_after(""),
            "INT" => format!("\"0\" | [1-9] [0-9]{{0,17}} | {}", at_most(&i64::MAX.to_string())),
            t if is_token(t) => chars(n),
            _ => syntax(&spaced(n, &edges, &mut Edge::new()), gbnf_name),
        };
        out.push_str(&format!("{} ::= {}\n", gbnf_name(name), body));
    }
    out.push_str("ident-rest ::= [a-z0-9_]*\n");
    out.push_str("ws ::= ( \" \" | nl )?\n");
    out.push_str("ws1 ::= \" \" | nl\n");
    out.push_str("nl ::= \"\\n\"{1,3} [ \\t]{0,40}\n");
    out
}

fn gbnf_name(name: &str) -> String {
    name.to_lowercase().replace('_', "-")
}

/// A token rule: no whitespace inside.
fn chars(n: &Node) -> String {
    match n {
        Node::Lit(s) => quote(s),
        Node::Class(c) => c.clone(),
        Node::Seq(v) => v.iter().map(chars).collect::<Vec<_>>().join(" "),
        Node::Alt(v) => format!("( {} )", v.iter().map(chars).collect::<Vec<_>>().join(" | ")),
        Node::Rep(n, op) if matches!(**n, Node::Seq(_)) => format!("( {} ){}", chars(n), op),
        Node::Rep(n, op) => format!("{}{}", chars(n), op),
        Node::Ref(r) => panic!("token rules do not nest: {}", r),
    }
}

/// A syntax rule with the whitespace written in: before each token, unless it starts the rule. `left` is every
/// token that may come directly before, and becomes every token that may come directly after.
fn spaced(n: &Node, e: &Edges, left: &mut Edge) -> Node {
    match n {
        Node::Lit(_) | Node::Ref(_) => {
            let right = e.of(n, true).0;
            let must = left.iter().any(|l| right.iter().any(|r| glued(l, r)));
            let starts = left.is_empty();
            *left = e.of(n, false).0;
            if starts {
                return n.clone();
            }
            Node::Seq(vec![Node::Ref(if must { "ws1" } else { "ws" }.into()), n.clone()])
        }
        Node::Seq(v) => Node::Seq(v.iter().map(|n| spaced(n, e, left)).collect()),
        Node::Alt(v) => {
            let before = std::mem::take(left);
            let alt = |n| {
                let mut l = before.clone();
                let s = spaced(n, e, &mut l);
                left.extend(l);
                s
            };
            Node::Alt(v.iter().map(alt).collect())
        }
        Node::Rep(n, op) => {
            assert!(!left.is_empty(), "tato.ebnf: a rule may not start with an optional part; use a recursive alternative");
            let mut l = left.clone();
            if *op != '?' {
                l.extend(e.of(n, false).0);
            }
            let s = spaced(n, e, &mut l);
            left.extend(l);
            Node::Rep(Box::new(s), *op)
        }
        Node::Class(_) => unreachable!("character class outside a token rule"),
    }
}

/// A syntax rule as text. GBNF and Lark write the same but for the names.
fn syntax(n: &Node, name: fn(&str) -> String) -> String {
    let list = |v: &[Node], sep: &str| {
        let part = |n: &Node| if matches!(n, Node::Alt(_)) { format!("( {} )", syntax(n, name)) } else { syntax(n, name) };
        v.iter().map(part).collect::<Vec<_>>().join(sep)
    };
    match n {
        Node::Lit(s) => quote(s),
        Node::Ref(r) => name(r),
        Node::Seq(v) => list(v, " "),
        Node::Alt(v) => list(v, " | "),
        Node::Rep(n, op) => format!("( {} ){}", syntax(n, name), op),
        Node::Class(_) => unreachable!("character class outside a token rule"),
    }
}

/// The rest of an identifier that starts with `prefix`, walking the keywords as a trie so that none can be spelled.
fn ident_after(prefix: &str) -> String {
    let reserved = || KEYWORDS.iter().copied().chain(["_"]);
    let next: BTreeSet<char> = reserved().filter_map(|w| w.strip_prefix(prefix)?.chars().next()).collect();
    let alphabet = if prefix.is_empty() { "_abcdefghijklmnopqrstuvwxyz" } else { "0123456789_abcdefghijklmnopqrstuvwxyz" };
    let mut alts = vec![format!("{} ident-rest", class(alphabet.chars().filter(|c| !next.contains(c))))];
    alts.extend(next.iter().map(|c| format!("\"{}\" {}", c, ident_after(&format!("{}{}", prefix, c)))));
    let may_stop = !prefix.is_empty() && reserved().all(|w| w != prefix);
    match prefix {
        "" => alts.join(" | "),
        _ => format!("( {} ){}", alts.join(" | "), if may_stop { "?" } else { "" }),
    }
}

/// A character class from sorted characters, with runs written as ranges.
fn class(cs: impl Iterator<Item = char>) -> String {
    let mut runs: Vec<(char, char)> = vec![];
    for c in cs {
        match runs.last_mut() {
            Some((_, b)) if *b as u32 + 1 == c as u32 => *b = c,
            _ => runs.push((c, c)),
        }
    }
    let parts: Vec<String> = runs.iter().map(|&(a, b)| if a == b { a.to_string() } else { format!("{}-{}", a, b) }).collect();
    format!("[{}]", parts.concat())
}

/// Numbers with as many digits as `max` and no greater.
fn at_most(max: &str) -> String {
    let (head, rest) = (&max[..1], &max[1..]);
    let d: u8 = head.parse().unwrap();
    let equal = if rest.is_empty() { format!("\"{}\"", head) } else { format!("\"{}\" ( {} )", head, at_most(rest)) };
    let least = if max.len() == 19 { 1 } else { 0 };
    if d == least {
        return equal;
    }
    format!("[{}-{}]{} | {}", least, d - 1, if rest.is_empty() { String::new() } else { format!(" [0-9]{{{}}}", rest.len()) }, equal)
}

/// Lark, the form llguidance takes (the guidance backend of vLLM and SGLang). The whitespace is the GBNF's: what
/// `%ignore` skips is never required, so `fnsize` would do for `fn size`.
pub fn lark() -> String {
    // The GBNF of a token is a regex once the spaces and quotes are gone.
    let regex = |gbnf: String| gbnf.replace("ident-rest", "[a-z0-9_]*").replace([' ', '"'], "");
    let rules = rules();
    let edges = Edges::new(&rules);
    let mut out = String::from("// Generated from docs/grammar/tato.ebnf by `tato grammar lark`. Do not edit.\n");
    out.push_str("start: ws item ( NL item )* ws\n");
    for (name, n) in rules.iter().filter(|(name, _)| name != "program") {
        let body = match name.as_str() {
            "IDENT" => format!("/{}/", regex(ident_after(""))),
            "INT" => format!("/0|[1-9][0-9]{{0,17}}|{}/", regex(at_most(&i64::MAX.to_string()))),
            "DOC" => "/\\/\\/\\/[^\\n]*\\n/".to_string(),
            t if is_token(t) => lark_token(n),
            _ => syntax(&spaced(n, &edges, &mut Edge::new()), str::to_string),
        };
        out.push_str(&format!("{}: {}\n", name, body));
    }
    out.push_str("ws: ( \" \" | NL )?\n");
    out.push_str("ws1: \" \" | NL\n");
    out.push_str("NL: /\\n{1,3}[ \\t]{0,40}/\n");
    out
}

fn lark_token(n: &Node) -> String {
    let list = |v: &[Node], sep: &str| v.iter().map(lark_token).collect::<Vec<_>>().join(sep);
    match n {
        Node::Lit(s) => quote(s),
        Node::Class(c) => format!("/{}/", c),
        Node::Seq(v) => list(v, " "),
        Node::Alt(v) => format!("( {} )", list(v, " | ")),
        Node::Rep(n, op) if matches!(**n, Node::Seq(_)) => format!("( {} ){}", lark_token(n), op),
        Node::Rep(n, op) => format!("{}{}", lark_token(n), op),
        Node::Ref(r) => panic!("token rules do not nest: {}", r),
    }
}

/// An XGrammar structural tag: free text, and tato held to the grammar inside every ```` ```tato ```` fence.
pub fn structural_tag() -> String {
    let tag = serde_json::json!({
        "type": "structural_tag",
        "format": {
            "type": "triggered_tags",
            "triggers": ["```tato"],
            "tags": [{
                "type": "tag",
                "begin": "```tato\n",
                "content": { "type": "grammar", "grammar": gbnf() },
                "end": "```"
            }]
        }
    });
    format!("{}\n", serde_json::to_string_pretty(&tag).unwrap())
}
