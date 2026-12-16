//! Guesses at what was meant, for errors found before there is an AST (E01xx). A guess is plain text edits, best
//! first. `recover` tries each one before anyone sees it, so a rule here may be wrong about a program, as long as a
//! later one is right: `last_resort` always is.

use crate::diag::{is_hidden, Diag, Edit, Fix, Span};
use crate::lexer::{Tok, Token, FOREIGN, KEYWORDS};

pub const ITEMS: &[&str] = &["type", "fn", "tool", "machine", "rule", "test"];

/// What the parser needed at the token it stopped on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Want {
    Punct(&'static str),
    Kw(&'static str),
    /// A `{`, and what it would open.
    Body(&'static str),
    Item,
    Name,
    /// A name in a pattern.
    Binding,
    Type,
    /// The name of a type, variant, machine or state.
    Upper,
    Text,
    Value,
    /// The value of a block whose last statement ended in `;`, or that is empty.
    Tail,
    Member,
    Pattern,
    /// The end of a statement: `;`, or the block's `}`.
    End,
    /// A line of a machine.
    Line,
}

impl Want {
    fn describe(self) -> String {
        match self {
            Want::Punct(t) | Want::Kw(t) => format!("`{}`", t),
            Want::Body(why) => format!("`{{` {}", why),
            Want::Item => "an item (`type`, `fn`, `tool`, `machine`, `rule` or `test`)".into(),
            Want::Name | Want::Binding => "a snake_case name".into(),
            Want::Type | Want::Upper => "an UpperCamelCase name".into(),
            Want::Text => "a string literal".into(),
            Want::Value | Want::Tail => "an expression".into(),
            Want::Member => "a field or member name after `.`".into(),
            Want::Pattern => "a pattern (`Variant`, `Variant(x)` or `_`)".into(),
            Want::End => "`;` or `}`".into(),
            Want::Line => "`on`, `never` or `}` in machine".into(),
        }
    }
}

// ---- text helpers ----

/// Deletes `s` without leaving a double space, a blank line or two words run together.
pub fn cut(src: &str, s: Span) -> Edit {
    let (before, after) = (&src[..s.start], &src[s.end..]);
    let line = Span::new(before.rfind('\n').map_or(0, |i| i + 1), after.find('\n').map_or(src.len(), |i| s.end + i + 1));
    if src[line.start..s.start].trim().is_empty() && src[s.end..line.end].trim().is_empty() {
        return Edit::delete(line);
    }
    let blank = [' ', '\t'];
    if after.trim_start_matches(blank).starts_with('\n') || after.trim().is_empty() {
        return Edit::delete(Span::new(before.trim_end_matches(blank).len(), s.end));
    }
    if before.is_empty() || before.ends_with(|c: char| c.is_whitespace() || c == '(' || c == '[') {
        return Edit::delete(Span::new(s.start, src.len() - after.trim_start_matches(blank).len()));
    }
    let glues = before.ends_with(is_word) && after.starts_with(is_word);
    Edit::replace(s, if glues { " " } else { "" })
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub fn snake(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    for (i, ch) in c.iter().enumerate() {
        let starts_word = ch.is_ascii_uppercase() && i > 0 && c[i - 1] != '_';
        let lower_beside = i > 0 && !c[i - 1].is_ascii_uppercase() || c.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
        if starts_word && lower_beside {
            out.push('_');
        }
        out.push(ch.to_ascii_lowercase());
    }
    legal(out)
}

pub fn camel(s: &str) -> String {
    let shouting = !s.chars().any(|c| c.is_ascii_lowercase());
    s.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let (head, tail) = w.split_at(1);
            head.to_ascii_uppercase() + &if shouting { tail.to_ascii_lowercase() } else { tail.to_string() }
        })
        .collect()
}

/// How many letters have to change to make `a` into `b`.
pub fn distance(a: &str, b: &str) -> usize {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    // Names are short, and there can be many to compare.
    let (mut short, mut long) = ([0; 32], vec![]);
    let row: &mut [usize] = if b.len() < short.len() {
        &mut short[..=b.len()]
    } else {
        long.resize(b.len() + 1, 0);
        &mut long
    };
    row.iter_mut().enumerate().for_each(|(j, n)| *n = j);
    for (i, x) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (diagonal + !x.eq_ignore_ascii_case(y) as usize).min(above + 1).min(row[j] + 1);
            diagonal = above;
        }
    }
    row[b.len()]
}

/// Is `a` a slip for the keyword `kw`?
fn slip(a: &str, kw: &str) -> bool {
    let other = ["elif", "elsif", "elseif"].contains(&a);
    a != kw && !other && a.len() > 1 && a.as_bytes()[0] == kw.as_bytes()[0] && distance(a, kw) <= if kw.len() > 3 { 2 } else { 1 }
}

/// What to call the state a machine ends in.
pub const END: &[&str] = &["Done", "Finished", "Ended"];

/// The first of `names` that may be used, or the first one with a number.
pub fn free(names: &[&str], may: impl Fn(&str) -> bool) -> String {
    let numbered = (2..).map(|n| format!("{}{}", names[0], n));
    names.iter().map(|n| n.to_string()).chain(numbered).find(|n| may(n)).unwrap()
}

/// A name that is not a keyword.
fn legal(s: String) -> String {
    if KEYWORDS.contains(&s.as_str()) || s == "_" {
        s + "_"
    } else {
        s
    }
}

/// Every place `word` stands on its own in `src`, outside strings and doc lines.
pub fn occurrences(src: &str, word: &str, from: usize) -> Vec<Span> {
    words(src, from).into_iter().filter(|s| &src[s.start..s.end] == word).collect()
}

/// Every word in `src`, outside strings and doc lines.
pub fn words(src: &str, from: usize) -> Vec<Span> {
    let (b, mut i, mut out) = (src.as_bytes(), from, vec![]);
    while i < b.len() {
        if b[i] == b'"' {
            i += 1;
            while i < b.len() && b[i] != b'"' && b[i] != b'\n' {
                i += 1 + (b[i] == b'\\') as usize;
            }
            i += 1;
        } else if src[i..].starts_with("//") {
            i += src[i..].find('\n').unwrap_or(src.len() - i);
        } else if is_word(b[i] as char) {
            let start = i;
            while i < b.len() && is_word(b[i] as char) {
                i += 1;
            }
            out.push(Span::new(start, i));
        } else {
            i += src[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

// ---- lexical errors ----

/// E0104: a comment becomes a doc line on the item it belongs to, so nothing that was written is lost.
pub fn comment(src: &str, start: usize, before: &[Token]) -> Diag {
    let mut end = start;
    loop {
        let rest = &src[end..];
        end += if rest.starts_with("/*") { rest.find("*/").map_or(rest.len(), |i| i + 2) } else { rest.find('\n').unwrap_or(rest.len()) };
        // Lines with nothing between them are one comment.
        let gap = src[end..].len() - src[end..].trim_start().len();
        let next = &src[end + gap..];
        let more = next.starts_with("/*") || next.starts_with("//") && !next.starts_with("///");
        if !more || src[end..end + gap].matches('\n').count() != 1 {
            break;
        }
        end += gap;
    }
    let span = Span::new(start, end);
    let msg = "`//` comments are not allowed; the only comment form is a `///` doc line directly above an item";
    Diag::error("E0104", span, msg, vec![to_doc(src, span, before)])
}

fn to_doc(src: &str, span: Span, before: &[Token]) -> Fix {
    let strip = |l: &str| l.trim().trim_start_matches(['/', '*', '#', '!']).trim_end_matches("*/").trim().to_string();
    let text: Vec<String> = src[span.start..span.end].lines().map(strip).filter(|l| l.chars().any(char::is_alphanumeric)).collect();
    let docs = text.iter().map(|l| format!("/// {}", l).trim_end().to_string()).collect::<Vec<_>>();
    if docs.is_empty() {
        return Fix::safe("remove it", vec![cut(src, span)]);
    }
    let mut depth = 0usize;
    let mut item = None;
    for t in before {
        match t.tok {
            Tok::Punct("(" | "[" | "{") => depth += 1,
            Tok::Punct(")" | "]" | "}") => depth = depth.saturating_sub(1),
            Tok::Kw(k) if ITEMS.contains(&k) => item = Some(t),
            _ => {}
        }
    }
    let trailing = before.last().is_some_and(|t| !src[t.span.end..span.start].contains('\n'));
    let next = src[span.end..].lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with("//")).unwrap_or("");
    let goes_on = ["{", "|", "=", "-", ",", ":", "uses", "requires", "ensures"].iter().any(|p| next.starts_with(p));
    if depth == 0 && !trailing && !goes_on && !next.is_empty() {
        return Fix::safe("make it a `///` doc line", vec![Edit::replace(span, docs.join("\n"))]);
    }
    let Some(t) = item else { return Fix::suggested("remove it", vec![cut(src, span)]) };
    let edits = vec![Edit::insert(t.span.start, docs.join("\n") + "\n"), cut(src, span)];
    let is_doc = src[span.start..].starts_with("///");
    let title = if is_doc { "move it above the item" } else { "move it to a `///` doc line above the item" };
    // After the last item there is no telling whether it was about that one.
    if depth == 0 && !trailing && next.is_empty() {
        Fix::suggested(title, edits)
    } else {
        Fix::safe(title, edits)
    }
}

/// E0102. `span` runs from the opening quote to the end of the line.
pub fn open_string(src: &str, span: Span) -> Diag {
    let line = src[span.start..span.end].trim_end();
    let mut text = line;
    while let Some(c) = text.chars().last().filter(|_| text.len() > 1) {
        let closes_nothing = |open: char| text.matches(c).count() > text.matches(open).count();
        let outside = match c {
            ')' => closes_nothing('('),
            ']' => closes_nothing('['),
            '}' => closes_nothing('{'),
            _ => c == ';' || c == ',' || c == ' ' && text.len() < line.len(),
        };
        if !outside {
            break;
        }
        text = &text[..text.len() - 1];
    }
    let mut fixes = vec![Fix::suggested("close the string", vec![Edit::insert(span.start + text.len(), "\"")])];
    if text.len() < line.len() {
        fixes.push(Fix::suggested("close the string at the end of the line", vec![Edit::insert(span.start + line.len(), "\"")]));
    }
    if let Some(close) = src[span.end..].find('"').map(|i| span.end + i) {
        let breaks = src[span.start..close].match_indices('\n').map(|(i, _)| Edit::replace(Span::new(span.start + i, span.start + i + 1), "\\n"));
        let fix = Fix::suggested("write the line breaks as `\\n`", breaks.collect());
        // Nothing on this line or the next ones looks like code: the string goes on.
        let prose = text.len() == line.len() && !src[span.start..close].contains(['{', '}', ';', '(']);
        fixes.insert(if prose { 0 } else { fixes.len() }, fix);
    }
    Diag::error("E0102", span, "unterminated string literal; add a closing `\"`", fixes)
}

/// E0103: a hidden character anywhere in the file — code, text or a `///` line. In text the
/// suggested fix writes the `\u{...}` escape, so a program that really needs one can say so.
pub fn hidden(src: &str) -> Option<Diag> {
    let (at, c) = src.char_indices().find(|(_, c)| is_hidden(*c))?;
    let span = Span::new(at, at + c.len_utf8());
    let line_start = src[..at].rfind('\n').map_or(0, |i| i + 1);
    let line = &src[line_start..at];
    let in_doc = line.trim_start().starts_with("///");
    let in_text = !in_doc && line.matches('"').count() % 2 == 1;
    let fix = if in_text {
        Fix::suggested(format!("write it as `\\u{{{:X}}}`", c as u32), vec![Edit::replace(span, format!("\\u{{{:X}}}", c as u32))])
    } else if in_doc {
        Fix::suggested("remove the hidden character", vec![Edit::delete(span)])
    } else {
        Fix::suggested("remove the hidden character", vec![Edit::replace(span, " ")])
    };
    Some(Diag::error("E0103", span, format!("hidden character U+{:04X} is not allowed in tato source", c as u32), vec![fix]))
}

/// E0103, for the backslash at `at`.
pub fn escape(src: &str, at: usize) -> Diag {
    let c = src[at + 1..].chars().next().unwrap();
    let span = Span::new(at, at + 1 + c.len_utf8());
    let hex = src[span.end..].trim_start_matches('{');
    let digits = hex.len() - hex.trim_start_matches(|c: char| c.is_ascii_hexdigit()).len();
    let braces = src[span.end..].len() - hex.len();
    let coded = if c == 'u' || c == 'x' { u32::from_str_radix(&hex[..digits.min(if braces > 0 { 6 } else { 4 })], 16).ok() } else { None };
    let fix = match coded.and_then(char::from_u32).filter(|c| !c.is_control() && *c != '"' && *c != '\\') {
        Some(ch) => {
            Fix::safe(format!("write the character `{}` itself", ch), vec![Edit::replace(Span::new(at, span.end + digits + 2 * braces), ch.to_string())])
        }
        None if c.is_ascii_alphanumeric() => Fix::suggested("escape the backslash", vec![Edit::insert(at, "\\")]),
        None => Fix::safe("remove the backslash", vec![Edit::delete(Span::new(at, at + 1))]),
    };
    Diag::error("E0103", span, "unknown escape sequence; use \\n \\t \\\" \\\\ or \\u{...}", vec![fix])
}

/// E0106: renames every use at once, so one misspelt name is one diagnostic.
pub fn case(src: &str, span: Span, before: &[Token], msg: String) -> Diag {
    let word = &src[span.start..span.end];
    if let Some(fix) = number(src, span, before) {
        return Diag::error("E0101", span, format!("expected an operator after a number, found `{}`", word), vec![fix]);
    }
    let shouting = !word.chars().any(|c| c.is_ascii_lowercase());
    let names_type = match before.last().map(|t| &t.tok) {
        Some(Tok::Kw("type" | "machine" | "states" | "initial" | "final" | "never") | Tok::Punct("|" | ":" | "->" | "~>" | "<")) => true,
        Some(Tok::Punct(",")) => before.iter().rev().find(|t| matches!(t.tok, Tok::Kw(_) | Tok::Punct("{" | "("))).is_some_and(|t| t.tok == Tok::Kw("states")),
        _ => false,
    };
    let upper = word.starts_with(|c: char| c.is_ascii_uppercase()) && (names_type || !shouting);
    let name = if upper { camel(word) } else { snake(word) };
    let edits = occurrences(src, word, span.start).into_iter().map(|s| Edit::replace(s, name.clone())).collect();
    let title = format!("rename it to `{}`", name);
    let fix = if occurrences(src, &name, 0).is_empty() { Fix::safe(title, edits) } else { Fix::suggested(title, edits) };
    Diag::error("E0106", span, msg, vec![fix])
}

/// `1_000`, `0xFF` and `10u64` lex as a number and a word; `span` is the word.
fn number(src: &str, span: Span, before: &[Token]) -> Option<Fix> {
    let last = before.last().filter(|t| matches!(t.tok, Tok::Int(_)) && t.span.end == span.start)?;
    let (word, whole) = (&src[span.start..span.end], Span::new(last.span.start, span.end));
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit() || c == '_');
    if digits(word) {
        return Some(Fix::safe("write the number without `_`", vec![Edit::replace(whole, src[whole.start..whole.end].replace('_', ""))]));
    }
    if let Some(v) = word.strip_prefix('x').and_then(|h| i64::from_str_radix(&h.replace('_', ""), 16).ok()) {
        return Some(Fix::safe("write the number in decimal", vec![Edit::replace(whole, v.to_string())]));
    }
    Some(Fix::suggested("remove the suffix: there is only one integer type", vec![Edit::delete(span)]))
}

/// E0103: a character that starts no token.
pub fn stray(src: &str, at: usize, before: &[Token]) -> Diag {
    let c = src[at..].chars().next().unwrap();
    let span = Span::new(at, at + c.len_utf8());
    let line = Span::new(at, src[at..].find('\n').map_or(src.len(), |i| at + i));
    let text = &src[line.start..line.end];
    let (span, fix) = match c {
        '#' => (line, to_doc(src, line, before)),
        '`' if text.starts_with("```") => (line, Fix::safe("remove the code fence", vec![cut(src, line)])),
        '\'' | '`' if text[1..].find(c).is_some_and(|i| !text[1..1 + i].contains(['"', '\\'])) => {
            let close = at + 1 + text[1..].find(c).unwrap();
            let quotes = [Span::new(at, at + 1), Span::new(close, close + 1)].map(|s| Edit::replace(s, "\""));
            (Span::new(at, close + 1), Fix::safe("use double quotes", quotes.to_vec()))
        }
        '\u{201c}' | '\u{ab}' if text.contains(['\u{201d}', '\u{bb}']) => {
            let close = text.find(['\u{201d}', '\u{bb}']).map(|i| Span::new(at + i, at + i + text[i..].chars().next().unwrap().len_utf8())).unwrap();
            (span.to(close), Fix::safe("use straight quotes", vec![Edit::replace(span, "\""), Edit::replace(close, "\"")]))
        }
        _ => {
            let same = match c {
                '\u{201c}' | '\u{201d}' | '\u{ab}' | '\u{bb}' => "\"",
                '\u{2264}' => "<=",
                '\u{2265}' => ">=",
                '\u{2260}' => "!=",
                '\u{2192}' => "->",
                '\u{21d2}' => "=>",
                '\u{d7}' => "*",
                '\u{f7}' => "/",
                '\u{2212}' | '\u{2013}' => "-",
                _ if c.is_whitespace() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}') => " ",
                _ => "",
            };
            let fix = match same {
                " " => Fix::safe("remove the invisible character", vec![Edit::replace(span, " ")]),
                "" => Fix::suggested(format!("remove `{}`", c), vec![cut(src, span)]),
                s => Fix::safe(format!("write `{}`", s), vec![Edit::replace(span, s)]),
            };
            (span, fix)
        }
    };
    let msg = if c.is_whitespace() || is_hidden(c) { format!("unexpected character U+{:04X}", c as u32) } else { format!("unexpected character `{}`", c) };
    Diag::error("E0103", span, msg, vec![fix])
}

// ---- syntax errors ----

pub fn syntax(src: &str, toks: &[Token], at: usize, want: Want) -> Diag {
    // Doc lines above an item are in their place. Then it is what stands before them that is unfinished.
    let item = (at..toks.len()).find(|i| !matches!(toks[*i].tok, Tok::Doc(_))).filter(|i| matches!(toks[*i].tok, Tok::Kw(k) if ITEMS.contains(&k)));
    if let Some(item) = item.filter(|i| *i > at && at > 0 && src[toks[at - 1].span.end..toks[at].span.start].contains('\n')) {
        return syntax(src, &[&toks[..at], &toks[item..]].concat(), at, want);
    }
    let mut padded = vec![Token { tok: Tok::Eof, span: Span::default() }; PAD];
    padded.extend_from_slice(toks);
    let c = Cx { src, toks: &padded, at: at + PAD };
    let mut fixes = vec![];
    c.guess(want, &mut fixes);
    c.last_resort(want, &mut fixes);
    let mut span = toks[at].span;
    let (code, msg) = match &toks[at].tok {
        Tok::Doc(_) => {
            let last = (at..).take_while(|i| matches!(toks[*i].tok, Tok::Doc(_))).last().unwrap();
            span = span.to(toks[last].span);
            fixes = vec![to_doc(src, span, &toks[..at])];
            ("E0107", "`///` doc line must sit directly above an item".to_string())
        }
        Tok::Punct(p) if FOREIGN.contains(p) => ("E0103", format!("unexpected character `{}`", p)),
        Tok::Punct("}") if want == Want::Tail => ("E0108", "block must end with an expression (remove the trailing `;` or add `()`)".into()),
        t => ("E0101", format!("expected {}, found {}", want.describe(), t.describe())),
    };
    Diag::error(code, span, msg, fixes)
}

/// The rules look back a few tokens, so there are this many in front that match nothing.
const PAD: usize = 4;

struct Cx<'a> {
    src: &'a str,
    toks: &'a [Token],
    /// The token the parser stopped on.
    at: usize,
}

/// Type names from other languages. The checker uses the same table for names that are spelt like types.
pub fn type_alias(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "i8" | "i16" | "i32" | "i64" | "i128" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "isize" | "int" | "int32" | "int64" | "uint" | "uint64"
        | "integer" | "long" | "number" | "num" | "nat" | "float" | "f32" | "f64" | "double" | "decimal" | "duration" | "timestamp" => "Int",
        "str" | "string" | "char" | "text" | "bytes" => "Text",
        "bool" | "boolean" => "Bool",
        "void" | "unit" | "nil" | "null" | "none" | "never" => "Unit",
        "vec" | "array" | "seq" | "list" | "slice" => "List",
        "maybe" | "optional" | "option" | "nullable" => "Option",
        "either" | "result" => "Result",
        _ => return None,
    })
}

/// Effect names from elsewhere.
pub fn effect_alias(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "print" | "console" | "stdout" | "stdin" | "log" | "logging" | "file" | "fs" | "disk" | "write" | "read" => "io",
        "network" | "http" | "https" | "web" | "rpc" | "api" | "socket" | "internet" | "post" => "net",
        "clock" | "now" | "date" | "datetime" | "timer" | "sleep" => "time",
        _ => return None,
    })
}

impl<'a> Cx<'a> {
    fn text(&self, i: usize) -> &'a str {
        self.toks.get(i).map_or("", |t| &self.src[t.span.start..t.span.end])
    }
    fn is(&self, i: usize, s: &str) -> bool {
        self.text(i) == s
    }
    fn any(&self, i: usize, s: &[&str]) -> bool {
        s.contains(&self.text(i))
    }
    fn span(&self, i: usize, j: usize) -> Span {
        self.toks[i].span.to(self.toks[j.min(self.toks.len() - 1)].span)
    }
    fn slice(&self, i: usize, j: usize) -> &'a str {
        let s = self.span(i, j);
        &self.src[s.start..s.end]
    }
    fn eof(&self, i: usize) -> bool {
        i + 1 >= self.toks.len()
    }
    fn ident(&self, i: usize) -> bool {
        matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::Ident(_)))
    }
    fn uident(&self, i: usize) -> bool {
        matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::UIdent(_)))
    }
    fn literal(&self, i: usize) -> bool {
        matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::Int(_) | Tok::Str(_) | Tok::Kw("true" | "false")))
    }
    fn opens_line(&self, i: usize) -> bool {
        i <= PAD || self.src[self.toks[i - 1].span.end..self.toks[i].span.start].contains('\n')
    }
    /// Can token `i` end an operand, so that an operator or a separator should follow?
    fn ends(&self, i: usize) -> bool {
        self.ident(i) || self.uident(i) || self.literal(i) || self.any(i, &[")", "]", "}", "?"])
    }
    fn starts(&self, i: usize) -> bool {
        self.ident(i) || self.uident(i) || self.literal(i) || self.any(i, &["(", "[", "{", "!", "-", "let", "if", "match"])
    }

    fn cut(&self, i: usize, j: usize) -> Edit {
        cut(self.src, self.span(i, j))
    }
    fn sub(&self, i: usize, j: usize, text: impl Into<String>) -> Edit {
        Edit::replace(self.span(i, j), text)
    }
    fn before(&self, i: usize, text: impl Into<String>) -> Edit {
        Edit::insert(self.toks[i].span.start, text)
    }
    fn after(&self, i: usize, text: impl Into<String>) -> Edit {
        Edit::insert(self.toks[i].span.end, text)
    }

    /// What goes between two things of which the first is at token `i`: a new line if that opened one, or else a space.
    fn gap_like(&self, i: usize) -> String {
        let start = self.toks[i].span.start;
        let lead = &self.src[self.src[..start].rfind('\n').map_or(0, |i| i + 1)..start];
        if lead.trim().is_empty() && start > 0 {
            format!("\n{}", lead)
        } else {
            " ".into()
        }
    }
    /// Puts `text` between the token the parser stopped on and the one before.
    fn fill(&self, text: &str) -> Edit {
        let gap = Span::new(self.toks[self.at - 1].span.end, self.toks[self.at].span.start);
        match self.src[gap.start..gap.end].contains('\n') {
            true => Edit::insert(gap.start, format!(" {}", text)),
            false => Edit::replace(gap, format!(" {} ", text)),
        }
    }

    fn close_of(&self, open: usize) -> Option<usize> {
        let mut depth = 0;
        for i in open..self.toks.len() {
            if self.any(i, &["(", "[", "{"]) {
                depth += 1;
            } else if self.any(i, &[")", "]", "}"]) {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        None
    }
    fn open_of(&self, close: usize) -> Option<usize> {
        let mut depth = 0;
        for i in (0..=close).rev() {
            if self.any(i, &[")", "]", "}"]) {
                depth += 1;
            } else if self.any(i, &["(", "[", "{"]) {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        None
    }
    /// Brackets still open just before token `i`, outermost first.
    fn open_at(&self, i: usize) -> Vec<usize> {
        let mut open = vec![];
        for j in 0..i {
            if self.any(j, &["(", "[", "{"]) {
                open.push(j);
            } else if self.any(j, &[")", "]", "}"]) {
                open.pop();
            }
        }
        open
    }
    fn closers(&self, open: &[usize]) -> String {
        open.iter()
            .rev()
            .map(|i| {
                if self.is(*i, "(") {
                    ")"
                } else if self.is(*i, "[") {
                    "]"
                } else {
                    " }"
                }
            })
            .collect()
    }

    /// The first token of the operand whose last token is `i`.
    fn operand(&self, mut i: usize) -> usize {
        loop {
            if self.is(i, "?") && i > 0 {
                i -= 1;
                continue;
            }
            if self.any(i, &[")", "]", "}"]) {
                let Some(open) = self.open_of(i) else { return i };
                let applied = !self.opens_line(open) && if self.is(open, "{") { self.uident(open - 1) } else { self.ends(open - 1) };
                if !applied {
                    return open;
                }
                i = open - 1;
                continue;
            }
            if self.is(i - 1, ".") && self.ends(i - 2) {
                i -= 2;
                continue;
            }
            return i;
        }
    }
    /// The last token of the operand that starts at `i`.
    fn operand_end(&self, mut i: usize) -> usize {
        while self.any(i, &["-", "!"]) {
            i += 1;
        }
        if self.any(i, &["(", "[", "{"]) {
            i = self.close_of(i).unwrap_or(i);
        }
        loop {
            if self.any(i + 1, &["(", "["]) && !self.opens_line(i + 1) || self.uident(i) && self.is(i + 1, "{") {
                match self.close_of(i + 1) {
                    Some(c) => i = c,
                    None => return i,
                }
            } else if self.is(i + 1, ".") && !self.eof(i + 2) {
                i += 2;
            } else if self.is(i + 1, "?") {
                i += 1;
            } else {
                return i;
            }
        }
    }
    /// The first token of the whole expression that token `i` is in.
    fn expr_start(&self, mut i: usize) -> usize {
        loop {
            if self.any(i, &[")", "]", "}"]) {
                i = self.open_of(i).unwrap_or(i);
            }
            if i == 0 || self.any(i - 1, &["=", ";", "{", "(", "[", ",", "=>", ":", "->", "return", "else", "}"]) {
                return i;
            }
            i -= 1;
        }
    }
    /// The last token of the expression that starts at `i`.
    fn expr_end(&self, i: usize) -> usize {
        let mut j = i;
        while !self.eof(j) {
            if self.any(j, &["(", "[", "{"]) {
                match self.close_of(j) {
                    Some(c) => j = c,
                    None => return self.toks.len() - 2,
                }
            }
            let (next, fresh) = (j + 1, self.eof(j + 1) || self.opens_line(j + 1));
            if self.eof(next) || self.any(next, &[",", ";", ")", "]", "}", "=>"]) || fresh && self.ends(j) && (self.starts(next) || self.any(next, ITEMS)) {
                return j;
            }
            j = next;
        }
        j
    }
    /// The keyword (`if`, `match`) whose block opens at `open`, if it is one of those.
    fn head_of(&self, open: usize, kw: &str) -> Option<usize> {
        let mut i = open;
        while i > 0 {
            i -= 1;
            if self.any(i, &[")", "]", "}"]) {
                i = self.open_of(i)?;
            } else if self.is(i, kw) {
                return Some(i);
            } else if self.any(i, &["{", "(", "[", ";", ",", "=>", "else"]) {
                return None;
            }
        }
        None
    }
    /// The fields of `type name = { .. }`, or of the record that has exactly `fields`.
    fn record(&self, test: impl Fn(&str, &[&str]) -> bool) -> Option<(&'a str, Vec<&'a str>)> {
        (0..self.toks.len()).filter(|i| self.is(*i, "type") && self.is(i + 2, "=") && self.is(i + 3, "{")).find_map(|i| {
            let fields = self.fields(i + 3)?;
            test(self.text(i + 1), &fields).then(|| (self.text(i + 1), fields))
        })
    }
    /// The names before a `:` directly inside the braces at `open`.
    fn fields(&self, open: usize) -> Option<Vec<&'a str>> {
        let (close, mut i, mut out) = (self.close_of(open)?, open + 1, vec![]);
        while i < close {
            if self.ident(i) && self.any(i + 1, &[":", "=", ",", "}"]) && self.any(i - 1, &["{", ","]) {
                out.push(self.text(i));
            }
            i = if self.any(i, &["(", "[", "{"]) { self.close_of(i)? + 1 } else { i + 1 };
        }
        Some(out)
    }
    /// The first and last tokens of each of the things between commas in the brackets at `open`.
    fn list(&self, open: usize) -> Option<Vec<(usize, usize)>> {
        let (close, mut i, mut from, mut out) = (self.close_of(open)?, open + 1, open + 1, vec![]);
        while i <= close {
            if i == close || self.is(i, ",") {
                if i > from {
                    out.push((from, i - 1));
                }
                from = i + 1;
            }
            i = if self.any(i, &["(", "[", "{"]) { self.close_of(i)? + 1 } else { i + 1 };
        }
        Some(out)
    }
    fn fresh(&self, name: &str) -> String {
        if occurrences(self.src, name, 0).is_empty() {
            name.to_string()
        } else {
            self.fresh(&format!("{}_", name))
        }
    }

    fn guess(&self, want: Want, out: &mut Vec<Fix>) {
        let at = self.at;
        self.misspelt(want, out);
        self.word_before(want, out);
        if self.eof(at) || self.any(at, ITEMS) && want != Want::Item && self.opens_line(at) {
            self.cut_short(want, out);
        }
        // `Text "a"`: a literal says what it is.
        if self.literal(at) && self.any(at - 1, &["Text", "String", "Int", "Bool"]) && want != Want::Punct("=") {
            out.push(Fix::safe(format!("remove `{}`", self.text(at - 1)), vec![self.cut(at - 1, at - 1)]));
        }
        match want {
            Want::Item => self.item(out),
            Want::Type => self.ty(out),
            Want::Name | Want::Binding | Want::Upper | Want::Member => self.name(want, out),
            Want::Value | Want::Tail => self.value(want, out),
            Want::Pattern | Want::Punct("=>") => self.pattern(want, out),
            Want::Text => self.string(out),
            _ => {}
        }
        if self.ends(at - 1) && !matches!(want, Want::Item | Want::Line) {
            self.after_operand(want, out);
        }
        self.header(want, out);
        self.machine(want, out);
        self.separator(want, out);
    }

    /// A keyword with a letter or two wrong: `fnal Open`, `machne Door {`, `lt x = 1;`, `macth x {`.
    fn misspelt(&self, want: Want, out: &mut Vec<Fix>) {
        let (at, w) = (self.at, self.at - 1);
        let write = |i: usize, kw: &str| Fix::safe(format!("write `{}`", kw), vec![self.sub(i, i, kw)]);
        if self.ident(at) {
            let expected: &[&str] = match want {
                Want::Kw(k) => &[k],
                Want::Item if self.ident(at + 1) || self.uident(at + 1) || matches!(self.toks[at + 1].tok, Tok::Str(_)) => ITEMS,
                Want::Line if !self.any(at + 1, &[":", "{"]) => &["on", "never"],
                Want::Body("to start the function body") => &["uses", "requires", "ensures"],
                _ => &[],
            };
            out.extend(expected.iter().find(|k| slip(self.text(at), k)).map(|k| write(at, k)));
        }
        let opens = self.any(w - 1, &[";", "{", "}", "=", "(", ",", "=>"]);
        if self.ident(w) && opens && !self.opens_line(at) && self.starts(at) {
            let binds = self.ident(at) && self.any(at + 1, &["=", ":"]);
            let kw = if binds { ["let"].as_slice() } else { &["match", "return", "if"] };
            out.extend(kw.iter().find(|k| slip(self.text(w), k)).map(|k| write(w, k)));
        }
    }

    /// The word before the error is what is wrong: `return x`, `let mut x`, `for x in`.
    fn word_before(&self, want: Want, out: &mut Vec<Fix>) {
        let (at, w) = (self.at, self.at - 1);
        if !self.ident(w) && !self.uident(w) || self.opens_line(at) {
            return;
        }
        match self.text(w) {
            "return" | "yield" if self.starts(at) => out.extend(self.early_return()),
            "mut" | "ref" | "var" | "const" if matches!(want, Want::Punct("=" | ":" | ")" | ",")) && self.any(w - 1, &["let", "(", ","]) => {
                out.push(Fix::safe(format!("remove `{}`: nothing is mutable", self.text(w)), vec![self.cut(w, w)]))
            }
            "var" | "const" | "val" | "auto" | "mut" if self.ident(at) => out.push(Fix::safe("write `let`", vec![self.sub(w, w, "let")])),
            "for" | "while" | "loop" | "foreach" | "repeat" | "until" => {
                let open = (at..self.toks.len()).find(|i| self.any(*i, &["{", ";"]) || self.eof(*i)).filter(|i| self.is(*i, "{"));
                let end = open.and_then(|o| self.close_of(o)).unwrap_or_else(|| self.expr_end(at));
                let hole = if self.any(end + 1, &[";", "}", ")", ","]) || self.eof(end + 1) { "todo()" } else { "todo();" };
                out.push(Fix::suggested("leave a hole: there are no loops, so this has to become a recursive fn", vec![self.sub(w, end, hole)]));
            }
            "rec" if self.is(w - 1, "let") => {
                let params = if self.is(at + 1, "=") && self.is(at + 2, "fn") { at + 3 } else { at + 1 };
                out.extend(self.local_fn(w - 1, at, params));
                out.push(Fix::safe("remove `rec`", vec![self.cut(w, w)]));
            }
            "switch" | "when" | "case" if self.starts(at) => out.push(Fix::safe("write `match`", vec![self.sub(w, w, "match")])),
            "not" => out.push(Fix::safe("write `!`", vec![Edit::replace(Span::new(self.toks[w].span.start, self.toks[at].span.start), "!")])),
            "new" | "await" | "async" | "unsafe" | "do" | "try" | "move" => out.push(Fix::safe(format!("remove `{}`", self.text(w)), vec![self.cut(w, w)])),
            "assert" if self.starts(at) => {
                let gap = Span::new(self.toks[w].span.end, self.toks[at].span.start);
                out.push(Fix::safe("call it: `assert(..)`", vec![Edit::replace(gap, "("), self.after(self.expr_end(at), ")")]))
            }
            "throw" | "raise" => {
                let gap = Span::new(self.toks[w].span.start, self.toks[at].span.start);
                out.push(Fix::suggested("return an `Err`", vec![Edit::replace(gap, "Err("), self.after(self.expr_end(at), ")")]))
            }
            _ if matches!(self.toks[at].tok, Tok::Str(_)) && self.text(w).len() == 1 && self.toks[w].span.end == self.toks[at].span.start => {
                out.push(Fix::suggested(format!("remove the `{}` prefix: strings have no interpolation", self.text(w)), vec![self.cut(w, w)]))
            }
            // `Int x = 5`
            _ if self.uident(w) && self.ident(at) && self.is(at + 1, "=") => {
                out.push(Fix::suggested("write `let name: Type`", vec![self.sub(w, at, format!("let {}: {}", self.text(at), self.text(w)))]))
            }
            _ => {}
        }
    }

    /// `return x` is just `x`, except in a guard clause: there the rest of the block has to become the `else`.
    fn early_return(&self) -> Option<Fix> {
        let (at, ret) = (self.at, self.at - 1);
        let end = self.expr_end(at);
        let mut edits = vec![self.cut(ret, ret)];
        let open = *self.open_at(ret).last()?;
        if !self.is(open, "{") || self.is(ret - 1, "=>") {
            return Some(Fix::safe("remove `return`: the last expression is the value", edits));
        }
        let close = self.close_of(open)?;
        if self.is(end + 1, ";") && end + 2 == close {
            edits.push(self.cut(end + 1, end + 1));
        }
        if self.head_of(open, "if").is_none() || self.is(close + 1, "else") {
            return Some(Fix::safe("remove `return`: the last expression is the value", edits));
        }
        let outer = self.close_of(*self.open_at(open).last()?)?;
        let rest = if self.is(close + 1, ";") {
            edits.push(self.cut(close + 1, close + 1));
            close + 2
        } else {
            close + 1
        };
        if rest < outer {
            edits.push(self.after(close, " else {"));
            edits.push(self.after(outer - 1, format!("{}}}", self.gap_like(rest))));
            Some(Fix::suggested("put the rest of the block in an `else`: there is no early return", edits))
        } else {
            edits.push(self.after(close, " else { () }"));
            Some(Fix::suggested("remove `return` and add an `else`", edits))
        }
    }

    /// The file ends, or the next item starts, with brackets still open or an item half written.
    fn cut_short(&self, want: Want, out: &mut Vec<Fix>) {
        let (at, open) = (self.at, self.open_at(self.at));
        if at == PAD {
            return;
        }
        let missing = self.eof(at) || !self.open_at(self.toks.len() - 1).is_empty();
        let hole = match want {
            Want::Value | Want::Tail => " todo()",
            Want::Type if self.is(at - 1, "(") => "Unit",
            Want::Type => " Unit",
            Want::Member => "x",
            Want::Punct(":") => ": Int",
            Want::Name | Want::Binding if self.is(at - 1, "(") => "x",
            Want::Name | Want::Binding => " x",
            _ => "",
        };
        let item = (PAD..at).rev().find(|i| self.any(*i, ITEMS) && self.opens_line(*i));
        let header = item.filter(|i| self.is(*i, "fn") && *i + 1 < at && !(*i..at).any(|j| self.is(j, "{") && !self.is(j - 1, "uses")));
        if let Some(i) = header {
            let (parens, arrow) = (if want == Want::Punct("(") { "()" } else { "" }, (i..at).any(|j| self.is(j, "->")));
            let name = if want == Want::Name {
                if self.is(at - 1, ",") {
                    " x: Int"
                } else {
                    "x: Int"
                }
            } else {
                hole
            };
            let name = if want == Want::Name && self.is(at - 1, "(") { "" } else { name };
            let rest = if arrow { " { todo() }" } else { " -> Unit { todo() }" };
            let text = format!("{}{}{}{}", parens, name, self.closers(&open), rest);
            out.push(Fix::suggested("finish the fn, with a hole for its body", vec![self.after(at - 1, text)]));
        } else if missing && (!open.is_empty() || !hole.is_empty()) {
            let n = if open.len() == 1 { "the bracket that is" } else { "the brackets that are" };
            out.push(Fix::suggested(format!("close {} still open", n), vec![self.after(at - 1, format!("{}{}", hole, self.closers(&open)))]));
        }
        if item == Some(at - 1) {
            out.push(Fix::suggested(format!("remove `{}`", self.text(at - 1)), vec![self.cut(at - 1, at - 1)]));
        }
        if !missing && self.is(at, "fn") {
            out.extend(self.local_fn(at, at + 1, at + 2));
        }
    }

    /// Moves a fn out of the body it is in. Its name is token `name`, its parameters open at `params`.
    fn local_fn(&self, from: usize, name: usize, params: usize) -> Option<Fix> {
        let close = self.close_of(params).filter(|_| self.ident(name) && self.is(params, "(") && !self.open_at(from).is_empty())?;
        let body = |from: usize| (from..self.toks.len()).find(|i| self.is(*i, "{") && !self.is(i - 1, "uses"));
        let open = body(close + 1).filter(|o| !(close + 1..*o).any(|i| self.any(i, &[";", "=", "fn"])))?;
        let end = self.close_of(open)?;
        // What it uses of the parameters around it has to be passed on.
        let outer = (PAD..from).rev().find(|i| self.any(*i, &["fn", "test"]) && self.opens_line(*i))?;
        let outer_end = body(outer).and_then(|o| self.close_of(o))?;
        let binds = |x: &str| (params..end).any(|i| self.is(i, x) && (self.is(i - 1, "let") || i < close && self.is(i + 1, ":")));
        let uses = |x: &str| (open..end).any(|i| self.is(i, x) && !self.is(i - 1, ".") && !self.any(i + 1, &[":", "("]));
        let captured: Vec<(&str, &str)> = self.params(outer + 2).into_iter().filter(|(x, _)| uses(x) && !binds(x)).collect();
        let (names, decls): (Vec<&str>, Vec<String>) = captured.iter().map(|(x, t)| (*x, format!("{}: {}", x, t))).unzip();
        let (mut moved, mut edits) = (vec![], vec![]);
        if !captured.is_empty() {
            let add = |close: usize, what: &str| self.before(close, if self.is(close - 1, "(") { what.to_string() } else { format!(", {}", what) });
            moved.push(add(close, &decls.join(", ")));
            for i in (outer..outer_end).filter(|i| *i != name && self.is(*i, self.text(name)) && self.is(i + 1, "(")) {
                let edit = add(self.close_of(i + 1)?, &names.join(", "));
                if (open..end).contains(&i) {
                    moved.push(edit)
                } else {
                    edits.push(edit)
                }
            }
        }
        let mut text = self.src[..self.toks[end].span.end].to_string();
        moved.sort_by_key(|e| e.span.start);
        moved.iter().rev().for_each(|e| text.insert_str(e.span.start, &e.insert));
        let text = text[self.toks[params].span.start..].replace(&self.gap_like(from), if self.opens_line(from) { "\n" } else { " " });
        // Its doc lines go along.
        let (above, at) = (self.toks[from - 1].span.end, self.toks[from].span.start);
        let docs: String = self.src[above..at].lines().map(str::trim).filter(|l| l.starts_with("///")).map(|l| format!("{}\n", l)).collect();
        let start = self.src[above..at].find("///").map_or(at, |i| above + i);
        let last = if self.is(end + 1, ";") { end + 1 } else { end };
        edits.push(cut(self.src, Span::new(start, self.toks[last].span.end)));
        let gap = if self.src.ends_with('\n') { "\n" } else { "\n\n" };
        edits.push(Edit::insert(self.src.len(), format!("{}{}fn {}{}\n", gap, docs, self.text(name), text)));
        let passing = if names.is_empty() { String::new() } else { format!(", passing on `{}`", names.join("`, `")) };
        Some(Fix::suggested(format!("move the fn to the top level{}", passing), edits))
    }
    /// The names and types of the parameters in the parentheses at `open`.
    fn params(&self, open: usize) -> Vec<(&'a str, &'a str)> {
        let close = self.close_of(open).filter(|_| self.is(open, "(")).unwrap_or(open);
        let named = (open + 1..close).filter(|i| self.ident(*i) && self.is(i + 1, ":") && self.any(i - 1, &["(", ","]));
        named.map(|i| (self.text(i), self.slice(i + 2, self.type_end(i + 2)))).collect()
    }

    fn item(&self, out: &mut Vec<Fix>) {
        let (at, t) = (self.at, self.text(self.at));
        let name = self.ident(at + 1) || self.uident(at + 1);
        // `type Ids = List<Int>` reads as a type with a variant `List`, up to the `<`.
        if t == "<" && self.is(at - 2, "=") && self.is(at - 4, "type") {
            let end = self.type_end(at - 1);
            let (alias, ty, last) = (self.text(at - 3), self.slice(at - 1, end), if self.is(end + 1, ";") { end + 1 } else { end });
            if (at..=end).any(|i| self.is(i, alias)) {
                let node = vec![self.before(at - 1, format!("{}(", alias)), self.after(end, ")")];
                out.push(Fix::suggested("make it a variant: types have no aliases", node));
            } else {
                // In `type List = List<Int>` a `List<..>` elsewhere is still the built-in one.
                let used = |i: &usize| self.is(*i, alias) && !(at - 4..=last).contains(i) && !self.is(i + 1, "<");
                let mut edits = vec![self.cut(at - 4, last)];
                edits.extend((PAD..self.toks.len()).filter(used).map(|i| self.sub(i, i, ty)));
                out.push(Fix::safe(format!("write `{}` where it is used: types have no aliases", ty), edits));
            }
        }
        match t {
            ";" | ")" | "]" => out.push(Fix::safe(format!("remove `{}`", t), vec![self.cut(at, at)])),
            "}" => out.push(Fix::suggested("remove the extra `}`", vec![self.cut(at, at)])),
            "," if self.uident(at - 1) && self.uident(at + 1) => {
                let commas = (at..self.toks.len()).step_by(2).take_while(|i| self.is(*i, ",") && self.uident(i + 1));
                out.push(Fix::safe("separate variants with `|`", commas.map(|i| self.sub(i, i, " |")).collect()))
            }
            "pub" | "public" | "private" | "export" | "async" | "extern" | "inline" | "default" => {
                out.push(Fix::safe(format!("remove `{}`", t), vec![self.cut(at, at)]))
            }
            "func" | "def" | "function" | "fun" | "proc" | "sub" if name => out.push(Fix::safe("write `fn`", vec![self.sub(at, at, "fn")])),
            "enum" | "union" | "variant" if name && self.is(at + 2, "{") => {
                if let Some(close) = self.close_of(at + 2) {
                    let mut edits = vec![self.sub(at, at, "type"), self.sub(at + 2, at + 2, "=")];
                    let mut i = at + 3;
                    while i < close {
                        if self.is(i, ",") {
                            edits.push(if i + 1 == close { self.cut(i, i) } else { self.sub(i, i, " |") });
                        }
                        i = if self.any(i, &["(", "[", "{"]) { self.close_of(i).unwrap_or(close) + 1 } else { i + 1 };
                    }
                    edits.push(self.cut(close, close));
                    out.push(Fix::safe("write it as `type Name = A | B`", edits));
                }
            }
            "struct" | "record" | "class" | "interface" | "data" | "enum" | "object" | "schema" if name => {
                let mut edits = vec![self.sub(at, at, "type")];
                if !self.is(at + 2, "=") {
                    edits.push(self.before(at + 2, "= "));
                }
                out.push(Fix::safe("write it as `type Name = { .. }`", edits))
            }
            "state" | "state_machine" | "statemachine" | "fsm" if name => out.push(Fix::safe("write `machine`", vec![self.sub(at, at, "machine")])),
            "import" | "use" | "module" | "mod" | "package" | "from" | "include" | "open" | "using" | "require" if !self.is(at + 2, "{") => {
                let end = (at..).find(|i| self.eof(i + 1) || self.opens_line(i + 1)).unwrap();
                out.push(Fix::suggested("remove it: a program is one file", vec![self.cut(at, end)]))
            }
            "let" | "const" | "val" | "var" | "static" if name => out.extend(self.constant()),
            _ if self.ident(at) && self.is(at + 1, "(") => out.push(Fix::safe("write `fn`", vec![self.before(at, "fn ")])),
            _ => {}
        }
        // `impl X { fn .. }`, `module M { .. }`: keep what is inside.
        let open = (at..at + 4).find(|i| self.is(*i, "{") && self.any(i + 1, ITEMS));
        if let Some((open, close)) = open.and_then(|o| Some((o, self.close_of(o)?))) {
            out.push(Fix::suggested("remove the wrapper: items live at the top level", vec![self.cut(at, open), self.cut(close, close)]));
        }
    }

    /// `const MAX: Int = 5;` at the top level becomes `fn max() -> Int { 5 }`.
    fn constant(&self) -> Option<Fix> {
        let at = self.at;
        let eq = (at + 2..at + 12).find(|i| self.is(*i, "="))?;
        let ty = if self.is(at + 2, ":") {
            self.slice(at + 3, eq - 1).to_string()
        } else {
            match self.toks[eq + 1].tok {
                Tok::Int(_) => "Int",
                Tok::Str(_) => "Text",
                Tok::Kw("true" | "false") => "Bool",
                _ => "Unit",
            }
            .to_string()
        };
        let (name, end) = (self.text(at + 1), self.expr_end(eq + 1));
        if (at + 2..=end).any(|i| self.is(i, name)) {
            return None;
        }
        let mut edits = vec![self.sub(at, eq, format!("fn {}() -> {} {{", snake(name), ty)), self.after(end, " }")];
        if self.is(end + 1, ";") {
            edits.push(Edit::delete(self.toks[end + 1].span));
        }
        let uses = (PAD..self.toks.len()).filter(|i| *i != at + 1 && self.is(*i, name) && !self.is(i - 1, "."));
        edits.extend(uses.map(|i| self.sub(i, i, format!("{}()", snake(name)))));
        Some(Fix::suggested("make it a fn with no parameters", edits))
    }

    fn ty(&self, out: &mut Vec<Fix>) {
        let (at, t) = (self.at, self.text(self.at));
        match t {
            "mut" | "ref" | "dyn" | "impl" | "const" | "&" | "*" => out.push(Fix::safe(format!("remove `{}`", t), vec![self.cut(at, at)])),
            "(" if self.is(at + 1, ")") => out.push(Fix::safe("write `Unit`", vec![self.sub(at, at + 1, "Unit")])),
            "(" if self.is(at + 2, ")") => out.push(Fix::safe("remove the parentheses", vec![self.cut(at, at), self.cut(at + 2, at + 2)])),
            "[" => {
                if let Some(close) = self.close_of(at).filter(|c| *c > at + 1) {
                    out.push(Fix::safe("write `List<T>`", vec![self.sub(at, at, "List<"), self.sub(close, close, ">")]))
                }
            }
            "=" if self.is(at - 1, ":") => out.push(Fix::safe("remove the `:`", vec![self.cut(at - 1, at - 1)])),
            _ if self.ident(at) => {
                let name = type_alias(t).map_or_else(|| camel(t), str::to_string);
                let exact = type_alias(t).is_some() && !matches!(t, "float" | "f32" | "f64" | "double" | "decimal");
                out.push(if exact {
                    Fix::safe(format!("write `{}`", name), vec![self.sub(at, at, name)])
                } else {
                    Fix::suggested(format!("write `{}`", name), vec![self.sub(at, at, name)])
                })
            }
            _ if matches!(self.toks[at].tok, Tok::Str(_)) => out.push(Fix::suggested("write `Text`", vec![self.sub(at, at, "Text")])),
            _ => {}
        }
        if self.any(at, &["(", "{", "fn"]) {
            let mut end = (at..).find(|i| self.any(*i, &["(", "{"]) || self.eof(*i)).and_then(|o| self.close_of(o)).unwrap_or(at);
            if self.is(end + 1, "->") {
                end += 2;
            }
            out.push(Fix::suggested("write `Unit`: types are names, with no tuples or function types", vec![self.sub(at, end, "Unit")]));
        }
        if self.any(at, &["{", ")", ",", "}", ";", "uses", "requires", "ensures", "="]) {
            out.push(Fix::suggested("add the type", vec![self.before(at, if self.is(at, "{") || self.is(at, "=") { "Unit " } else { "Unit" })]));
        }
    }

    fn name(&self, want: Want, out: &mut Vec<Fix>) {
        let (at, t) = (self.at, self.text(self.at));
        let rename = |to: String| vec![Fix::suggested(format!("write `{}`", to), vec![self.sub(at, at, to)])];
        if want == Want::Member {
            self.member(out);
        }
        if want == Want::Binding && !self.any(at, KEYWORDS) {
            self.nested_pattern(out);
        }
        if want == Want::Upper {
            if self.any(at, &["|", ":"]) {
                out.push(Fix::safe(format!("remove `{}`", t), vec![self.cut(at, at)]));
            }
            if self.any(at - 1, &["type", "machine"]) && self.any(at, &["=", "{"]) {
                out.push(Fix::suggested("add a name", vec![self.after(at - 1, format!(" {}", self.fresh("Unnamed")))]));
            }
            // `type Color = { Red, Green }` is handled where the `{` promised a field.
            if self.ident(at) && self.any(at - 1, &["type", "machine"]) {
                let names_type = |i: &usize| self.is(*i, t) && (self.any(i - 1, &["type", "machine", ":", "->", "<"]) || self.any(i + 1, &["{", "."]));
                let edits = (PAD..self.toks.len()).filter(names_type).map(|i| self.sub(i, i, camel(t))).collect();
                let fix = if occurrences(self.src, &camel(t), 0).is_empty() { Fix::safe } else { Fix::suggested };
                out.push(fix(format!("rename it to `{}`", camel(t)), edits));
            }
            if self.ident(at) {
                let variants =
                    (at..self.toks.len()).take_while(|i| !self.any(*i, ITEMS) && !self.eof(*i)).filter(|i| self.ident(*i) && self.any(i - 1, &["=", "|"]));
                let edits: Vec<Edit> = variants.map(|i| self.sub(i, i, camel(self.text(i)))).collect();
                if edits.len() > 1 {
                    out.push(Fix::suggested("write the variants in UpperCamelCase", edits));
                }
                out.extend(rename(camel(t)));
            }
            if self.is(at - 1, "=") && self.is(at - 3, "type") {
                self.type_body(out);
            }
            return;
        }
        if want == Want::Name && self.is(at - 1, "let") {
            self.destructure(out);
        }
        let in_braces = self.open_at(at).last().copied().filter(|o| self.is(*o, "{"));
        if let Some(open) = in_braces.filter(|o| self.uident(o - 1)) {
            self.record_literal(open, out);
        }
        if let Some(open) = in_braces.filter(|o| *o + 1 == at && self.is(o - 1, "=") && self.uident(at)) {
            if let Some(close) = self.close_of(open) {
                let mut edits = vec![self.cut(open, open)];
                edits.extend((at..close).filter(|i| self.is(*i, ",")).map(|i| if i + 1 == close { self.cut(i, i) } else { self.sub(i, i, " |") }));
                edits.push(self.cut(close, close));
                out.push(Fix::safe("separate variants with `|`, with no braces", edits));
            }
        }
        if self.uident(at) && self.ident(at + 1) && want == Want::Name {
            out.push(Fix::safe("write `name: Type`", vec![self.sub(at, at + 1, format!("{}: {}", self.text(at + 1), t))]));
        }
        if let Tok::Str(s) = &self.toks[at].tok {
            if !s.is_empty() && s.chars().all(is_word) {
                out.extend(rename(snake(s)));
            }
        }
        if matches!(t, "(" | "=" | ":") && want == Want::Name {
            let gap = if self.any(at - 1, &["(", "{"]) { "" } else { " " };
            out.push(Fix::suggested("add a name", vec![self.after(at - 1, format!("{}{}", gap, self.fresh("unnamed")))]));
        }
        match t {
            "_" => out.extend(rename(self.fresh("_x"))),
            ")" | "}" if self.is(at - 1, ",") => out.push(Fix::safe("remove the trailing `,`", vec![self.cut(at - 1, at - 1)])),
            _ if self.any(at, KEYWORDS) => out.extend(rename(format!("{}_", t))),
            _ if self.uident(at) => out.extend(rename(snake(t))),
            _ => {}
        }
    }

    /// `type T = ` and then something that is neither a variant nor a record.
    fn type_body(&self, out: &mut Vec<Fix>) {
        let at = self.at;
        let end = (at..).find(|i| self.eof(i + 1) || self.opens_line(i + 1) && self.any(i + 1, ITEMS)).unwrap();
        if matches!(self.toks[at].tok, Tok::Str(_)) {
            let strings = (at..=end).step_by(2).take_while(|i| matches!(self.toks[*i].tok, Tok::Str(_)) && (*i == at || self.is(i - 1, "|")));
            let names: Vec<String> = strings.map(|i| camel(&snake(self.text(i).trim_matches('"')))).collect();
            if names.iter().all(|n| n.starts_with(|c: char| c.is_ascii_uppercase()) && n.chars().all(is_word)) {
                out.push(Fix::suggested("make each one a variant", vec![self.sub(at, at + 2 * names.len() - 2, names.join(" | "))]));
            }
        }
        if let Some(close) = self.close_of(at).filter(|_| self.is(at, "(")) {
            let types: Vec<String> = self.slice(at, close).trim_matches(['(', ')']).split(',').map(|t| t.trim().to_string()).collect();
            if types.iter().all(|t| !t.is_empty() && t.chars().all(is_word)) {
                let fields: Vec<String> = types.iter().enumerate().map(|(i, t)| format!("x{}: {}", i + 1, t)).collect();
                out.push(Fix::suggested("make it a record: there are no tuples", vec![self.sub(at, close, format!("{{ {} }}", fields.join(", ")))]));
            }
        }
        if !self.ident(at) && !self.is(at, "{") && !self.eof(at) && !self.any(at, &["|", ":"]) {
            let name = self.text(at - 2);
            out.push(Fix::suggested(
                "make it a type with one value",
                vec![self.sub(at, if self.any(at, ITEMS) { self.expr_end(at).min(end) } else { end }, name)],
            ));
        }
    }

    fn member(&self, out: &mut Vec<Fix>) {
        let (at, dot) = (self.at, self.at - 1);
        let start = self.operand(dot - 1);
        if let (Tok::Int(_), Tok::Int(_)) = (&self.toks[dot - 1].tok, &self.toks[at].tok) {
            out.push(Fix::suggested("write a whole number: there are no fractions", vec![Edit::delete(self.span(dot, at))]));
        }
        if self.any(at, &[".", "="]) {
            let end = (at..).find(|i| !self.any(*i, &[".", "="])).unwrap();
            let end = if self.starts(end) { self.operand_end(end) } else { end - 1 };
            out.push(Fix::suggested("leave a hole: there are no ranges", vec![self.sub(start, end, "todo()")]));
        }
        if matches!(self.toks[at].tok, Tok::Int(_)) {
            out.push(Fix::suggested("leave a hole: there are no tuples, so give the value a record type", vec![self.sub(start, at, "todo()")]));
        }
    }

    /// Inside `Name { .. }`, where a field name should come next.
    fn record_literal(&self, open: usize, out: &mut Vec<Fix>) {
        let at = self.at;
        if self.is(at, ".") && self.any(at + 1, &[".", ".."]) {
            let end = self.expr_end((at..).find(|i| !self.is(*i, ".")).unwrap());
            let edit = if self.is(end + 1, ",") {
                self.cut(at, end + 1)
            } else if self.is(at - 1, ",") {
                self.cut(at - 1, end)
            } else {
                self.cut(at, end)
            };
            out.push(Fix::suggested("remove the spread: a record literal lists every field", vec![edit]));
        }
        if self.is(at, "}") && at == open + 1 {
            let name = self.text(open - 1);
            match self.record(|n, _| n == name) {
                Some((_, fields)) => {
                    let all = fields.iter().map(|f| format!("{}: todo()", f)).collect::<Vec<_>>().join(", ");
                    out.push(Fix::suggested("list the fields", vec![self.sub(open, at, format!("{{ {} }}", all))]))
                }
                None => out.push(Fix::safe("remove the empty braces", vec![Edit::delete(Span::new(self.toks[open - 1].span.end, self.toks[at].span.end))])),
            }
        }
    }

    /// `let Some(x) = e;` and `let (a, b) = e;`
    fn destructure(&self, out: &mut Vec<Fix>) {
        let at = self.at;
        let Some(eq) = (at..).take_while(|i| !self.eof(*i) && !self.is(*i, ";")).find(|i| self.is(*i, "=")) else { return };
        let end = self.expr_end(eq + 1);
        let names: Vec<&str> = (at..eq).filter(|i| self.ident(*i)).map(|i| self.text(i)).collect();
        if self.uident(at) && self.is(at + 1, "(") && names.len() == 1 && self.close_of(at + 1) == Some(eq - 1) {
            let arms = format!(" {{ {} => {}, _ => todo() }}", self.slice(at, eq - 1), names[0]);
            let edits = vec![self.sub(at, eq - 1, names[0]), self.before(eq + 1, "match "), self.after(end, arms)];
            out.push(Fix::suggested("match on it: a `let` binds one name", edits));
        }
        if let Some(values) = self.list(eq + 1).filter(|v| self.is(at, "(") && self.is(eq + 1, "(") && v.len() == names.len()) {
            let reads = |n: &&str| (eq..end).any(|i| self.is(i, n));
            if !names.iter().any(reads) {
                let lets: Vec<String> = names.iter().zip(values).map(|(n, (i, j))| format!("{} = {}", n, self.slice(i, j))).collect();
                out.push(Fix::suggested("bind each name: there are no tuples", vec![self.sub(at, end, lets.join("; let "))]));
            }
        }
        if self.is(at, "(") && !names.is_empty() {
            let lets = names.iter().map(|n| format!("{} = todo()", n)).collect::<Vec<_>>().join("; let ");
            out.push(Fix::suggested("bind each name to a hole: there are no tuples", vec![self.sub(at, end, lets)]));
        }
        if self.is(at, "_") {
            out.push(Fix::safe("drop the `let`: `e;` is a statement", vec![self.cut(at - 1, eq)]));
        }
    }

    fn string(&self, out: &mut Vec<Fix>) {
        let at = self.at;
        if self.ident(at) || self.uident(at) {
            // A glob may have lexed as several tokens: `price_*`.
            let end = (at..).find(|i| self.eof(i + 1) || self.toks[*i].span.end != self.toks[i + 1].span.start || self.any(i + 1, &["(", ":", "{"])).unwrap();
            out.push(Fix::safe("put it in quotes", vec![self.sub(at, end, format!("\"{}\"", self.slice(at, end)))]));
        }
        out.push(Fix::suggested("add a name", vec![self.before(at, "\"unnamed\" ")]));
    }

    fn value(&self, want: Want, out: &mut Vec<Fix>) {
        let (at, t) = (self.at, self.text(self.at));
        let prev = self.text(at - 1);
        if want == Want::Tail && t == "}" {
            if prev == ";" {
                let semi = self.cut(at - 1, at - 1);
                let last = self.statement(at - 2);
                let of_if = self.open_of(at).is_some_and(|o| self.head_of(o, "if").is_some());
                if of_if && !self.is(at + 1, "else") {
                    // It is there for what it does, so it gives `()` and so does what is missing.
                    let end = if self.is(last, "let") { self.after(at - 1, " ()") } else { semi.clone() };
                    let ends = self.any(at + 1, &["}", ";", ")", ",", "]"]) || self.eof(at + 1);
                    let rest = self.after(at, format!(" else {{ () }}{}", if ends { "" } else { ";" }));
                    out.push(Fix::suggested("add an `else` that does nothing", vec![end, rest]));
                }
                if self.is(last, "let") && self.ident(last + 1) {
                    let name = format!("{}{}", self.gap_like(last), self.text(last + 1));
                    out.push(Fix::suggested("end the block with the name", vec![self.after(at - 1, name)]));
                } else {
                    out.push(Fix::suggested("remove the last `;`", vec![semi]));
                }
                out.push(Fix::suggested("end the block with `()`", vec![self.after(at - 1, " ()")]));
            } else {
                out.push(Fix::suggested("end the block with `()`", vec![self.fill("()")]));
            }
            out.push(Fix::suggested("leave a hole", vec![self.fill("todo()")]));
            return;
        }
        if prev == "," && self.any(at, &[")", "]", "}"]) {
            out.push(Fix::safe("remove the trailing `,`", vec![self.cut(at - 1, at - 1)]));
        }
        match t {
            "if" | "match" => {
                let mut end = (at..self.toks.len()).find(|i| self.is(*i, "{") && self.head_of(*i, t) == Some(at)).and_then(|o| self.close_of(o)).unwrap_or(at);
                while self.is(end + 1, "else") {
                    end = (end..self.toks.len()).find(|i| self.is(*i, "{")).and_then(|o| self.close_of(o)).unwrap_or(end + 1);
                }
                out.push(Fix::safe(format!("put the `{}` in parentheses", t), vec![self.before(at, "("), self.after(end, ")")]));
            }
            "let" if prev == "if" => out.extend(self.if_let()),
            "|" | "||" => {
                let body = if t == "||" { Some(at + 1) } else { (at + 1..self.toks.len()).find(|i| self.is(*i, "|")).map(|i| i + 1) };
                let end = self.expr_end(body.unwrap_or(at));
                out.push(Fix::suggested("leave a hole: there are no closures, so name a fn and call it", vec![self.sub(at, end, "todo()")]));
            }
            "fn" if self.is(at + 1, "(") || self.is(at + 2, "(") => {
                let params = if self.is(at + 1, "(") { at + 1 } else { at + 2 };
                if prev == "=" && self.is(at - 3, "let") && (params == at + 1 || self.is(at + 1, self.text(at - 2))) {
                    out.extend(self.local_fn(at - 3, at - 2, params));
                }
                out.push(Fix::suggested("leave a hole: there are no closures, so name a fn and call it", vec![self.sub(at, self.expr_end(at), "todo()")]))
            }
            "&" | "*" | "+" => out.push(Fix::safe(format!("remove `{}`", t), vec![self.cut(at, at)])),
            // `a === b`, `a !== b`, `a <> b`, `x += 1`, `x++`
            "=" if matches!(prev, "==" | "!=") => out.push(Fix::safe("remove the extra `=`", vec![self.cut(at, at)])),
            ">" if prev == "<" => out.push(Fix::safe("write `!=`", vec![self.sub(at - 1, at, "!=")])),
            "=" if matches!(prev, "+" | "-" | "*" | "/") && self.ident(at - 2) => self.assignment(at - 2, out),
            ":" => out.push(Fix::safe("remove the `:`", vec![self.cut(at, at)])),
            ";" if prev == ";" || prev == "{" => out.push(Fix::safe("remove the extra `;`", vec![self.cut(at, at)])),
            ";" if prev == "=" => out.push(Fix::suggested("leave a hole", vec![self.before(at, "todo()")])),
            _ if self.any(at, KEYWORDS)
                && self.any(at + 1, &[";", ",", ")", "}", ".", "+", "-", "*", "/", "==", "!=", "<", ">", "<=", ">=", "&&", "||", "]", "?"]) =>
            {
                out.push(Fix::suggested(format!("write `{}_`: `{}` is a keyword", t, t), vec![self.sub(at, at, format!("{}_", t))]))
            }
            _ => {}
        }
        if t == "+" && prev == "+" && self.ident(at - 2) {
            self.assignment(at - 2, out);
        }
        if self.any(at, &[")", "]", "}", ",", ";"]) && !matches!(prev, "," | ";" | "{" | "(") {
            out.push(Fix::suggested("leave a hole for the missing operand", vec![self.after(at - 1, " todo()")]));
        }
    }

    /// `x = e`, `x += e` and `x++`, as edits that leave only the new value of `x`, with the last token.
    fn new_value(&self, x: usize) -> Option<(usize, Vec<Edit>)> {
        let (name, op) = (self.text(x), self.text(x + 1));
        match (op, self.text(x + 2)) {
            ("=", _) => Some((self.expr_end(x + 2), vec![self.cut(x, x + 1)])),
            ("+" | "-", next) if next == op => Some((x + 2, vec![self.sub(x, x + 2, format!("{} {} 1", name, op))])),
            ("+" | "-" | "*" | "/", "=") => {
                let (first, last) = (x + 3, self.expr_end(x + 3));
                let mut edits = vec![self.sub(x, x + 2, format!("{} {}", name, op))];
                if op != "+" && self.operand_end(first) < last {
                    edits.extend([self.before(first, "("), self.after(last, ")")]);
                }
                Some((last, edits))
            }
            _ => None,
        }
    }
    fn assignment(&self, x: usize, out: &mut Vec<Fix>) {
        let (name, open) = (self.text(x), self.open_at(x));
        let (Some(block), Some((last, value))) = (open.last().copied(), self.new_value(x)) else { return };
        if open.len() == 1 || (block + 1..x).any(|i| self.is(i, name) && self.any(i - 1, &["let", "mut"])) {
            let plain = self.is(x + 1, "=");
            let edits = if plain { vec![self.before(x, "let ")] } else { [vec![self.before(x, format!("let {} = ", name))], value].concat() };
            out.push(Fix::suggested("bind a new name: nothing is mutable", edits));
            return;
        }
        // Nothing after this block would see a new name in it.
        if let Some(edits) = self.if_assigns(name, block) {
            out.push(Fix::suggested("let the `if` give the new value: nothing is mutable", edits));
        }
        out.push(Fix::suggested("leave a hole: nothing is mutable, so build a new value", vec![self.sub(x, last, "todo()")]));
    }
    /// `if c { x = a; } else { x = b; }` as `let x = if c { a } else { b };`. Its first block opens at `open`.
    fn if_assigns(&self, name: &str, mut open: usize) -> Option<Vec<Edit>> {
        let head = self.head_of(open, "if").filter(|h| self.statement(*h) == *h)?;
        let mut edits = vec![self.before(head, format!("let {} = ", name))];
        let close = loop {
            let (last, value) = self.new_value(open + 1).filter(|_| self.is(open + 1, name))?;
            let close = self.close_of(open)?;
            edits.extend(value);
            match close.checked_sub(last) {
                Some(1) => {}
                Some(2) if self.is(last + 1, ";") => edits.push(self.cut(last + 1, last + 1)),
                _ => return None,
            }
            if !self.is(close + 1, "else") {
                let given = self.is(open - 1, "else");
                edits.extend((!given).then(|| self.after(close, format!(" else {{ {} }}", name))));
                break close;
            }
            let next = if self.is(close + 2, "if") { close + 2 } else { close + 1 };
            open = (next..self.toks.len()).find(|i| self.is(*i, "{") && (next == close + 1 || self.head_of(*i, "if") == Some(next)))?;
        };
        edits.extend((!self.is(close + 1, ";")).then(|| self.after(close, ";")));
        (!self.is(close + 1, "}")).then_some(edits)
    }

    /// `if let P = e { a } else { b }` is `match e { P => { a }, _ => { b } }`.
    fn if_let(&self) -> Option<Fix> {
        let at = self.at;
        let eq = (at..self.toks.len()).find(|i| self.is(*i, "="))?;
        let open = (eq..self.toks.len()).find(|i| self.is(*i, "{") && !self.uident(i - 1))?;
        let close = self.close_of(open)?;
        let pat = self.slice(at + 1, eq - 1);
        let mut edits = vec![self.sub(at - 1, eq, "match"), self.before(open, format!("{{ {} => ", pat))];
        if self.is(close + 1, "else") {
            edits.push(Edit::replace(Span::new(self.toks[close].span.end, self.toks[close + 1].span.end), ", _ =>"));
            let mut end = close + 1;
            while self.is(end, "else") {
                end = (end..self.toks.len()).find(|i| self.is(*i, "{")).and_then(|o| self.close_of(o))? + 1;
            }
            edits.push(self.after(end - 1, " }"));
        } else {
            let semi = if self.any(close + 1, &["}", ";", ")", ","]) { "" } else { ";" };
            edits.push(self.after(close, format!(", _ => () }}{}", semi)));
        }
        Some(Fix::suggested("write it as a `match`", edits))
    }

    /// The first token of the statement that token `i` is in.
    fn statement(&self, mut i: usize) -> usize {
        loop {
            if self.any(i, &[")", "]", "}"]) {
                i = self.open_of(i).unwrap_or(i);
            }
            if i == 0 || self.any(i - 1, &[";", "{", "}"]) {
                return i;
            }
            i -= 1;
        }
    }

    fn pattern(&self, want: Want, out: &mut Vec<Fix>) {
        let (at, t) = (self.at, self.text(self.at));
        let open = self.open_at(at).last().copied().unwrap_or(0);
        let head = self.head_of(open, "match");
        let arrow = (at..self.toks.len()).find(|i| self.is(*i, "=>"));
        if want == Want::Pattern {
            let known = |s: &str| ["some", "none", "ok", "err"].contains(&s);
            match t {
                "|" | "." | "case" => out.push(Fix::safe(format!("remove `{}`", t), vec![self.cut(at, at)])),
                "else" => out.push(Fix::safe("write `_`", vec![self.sub(at, at, "_")])),
                "}" if at == open + 1 => out.push(Fix::suggested("add a `_` arm", vec![self.fill("_ => todo()")])),
                "," => out.push(Fix::safe("remove the extra `,`", vec![self.cut(at, at)])),
                _ if self.ident(at) && (self.is(at + 1, "(") || known(t)) => {
                    out.push(Fix::suggested(format!("write `{}`", camel(t)), vec![self.sub(at, at, camel(t))]))
                }
                _ if self.ident(at) => {
                    let mut edits = vec![self.sub(at, at, "_")];
                    if let (Some(h), Some(a)) = (head, arrow) {
                        let scrut = self.slice(h + 1, open - 1);
                        let plain = (h + 1..open).all(|i| self.ident(i) || self.is(i, "."));
                        let body = a + 1..=self.expr_end(a + 1);
                        edits.extend(body.filter(|i| plain && self.is(*i, t) && !self.is(i - 1, ".") && !self.is(i + 1, ":")).map(|i| self.sub(i, i, scrut)));
                    }
                    out.push(Fix::suggested("write `_`: a pattern cannot name the whole value", edits))
                }
                _ => {}
            }
            if self.literal(at) || t == "-" {
                out.extend(head.and_then(|h| self.if_chain(h, open)));
            }
            if let (Some(h), Some(close)) = (head, self.close_of(open)) {
                if self.any(at, &["[", "(", "-"]) || self.literal(at) {
                    out.push(Fix::suggested("leave a hole: patterns are variants only", vec![self.sub(h, close, "todo()")]));
                }
            }
            return;
        }
        match t {
            "->" | ":" | "=" if !self.is(at + 1, ":") => out.push(Fix::safe("write `=>`", vec![self.sub(at, at, "=>")])),
            "." if self.uident(at - 1) => out.push(Fix::safe("remove the type: variant names are global", vec![Edit::delete(self.span(at - 1, at))])),
            ":" if self.uident(at - 1) => out.push(Fix::safe("remove the type: variant names are global", vec![Edit::delete(self.span(at - 1, at + 1))])),
            "{" => {
                if let Some(close) = self.close_of(at) {
                    let names: Vec<&str> = (at + 1..close).filter(|i| self.ident(*i) && self.any(i + 1, &[",", "}"])).map(|i| self.text(i)).collect();
                    let binds = if names.is_empty() { "_".to_string() } else { names.join(", ") };
                    let gap = Span::new(self.toks[at - 1].span.end, self.toks[close].span.end);
                    out.push(Fix::safe("bind the values by position", vec![Edit::replace(gap, format!("({})", binds))]));
                }
            }
            _ if self.ident(at) && self.uident(at - 1) && self.is(at + 1, "=>") => {
                let gap = Span::new(self.toks[at - 1].span.end, self.toks[at].span.end);
                out.push(Fix::safe("put the name in parentheses", vec![Edit::replace(gap, format!("({})", t))]))
            }
            _ => {}
        }
        let Some(arrow) = arrow else { return };
        let end = self.expr_end(arrow + 1);
        if t == "|" {
            let (body, gap) = (self.slice(arrow + 1, end), self.gap_like(at - 1));
            let bars = (at..arrow).filter(|i| self.is(*i, "|"));
            let between = |i: usize| Span::new(self.toks[i - 1].span.end, self.toks[i + 1].span.start);
            out.push(Fix::suggested("give each variant its own arm", bars.map(|i| Edit::replace(between(i), format!(" => {},{}", body, gap))).collect()));
        }
        if t == "if" && head.is_some() {
            // Where the condition fails, a later arm decides.
            let pat = self.operand(at - 1);
            let close = self.close_of(open).unwrap_or(open);
            let mut later = (end + 1..close).filter(|i| self.is(*i, "=>")).map(|a| (self.operand(a - 1), a));
            let other = later.find(|(p, a)| self.is(*p, "_") || self.is(*p, self.text(pat)) && (p + 1..*a).all(|i| self.any(i, &["(", ")", ",", "_"])));
            let rest = other.map_or("todo()", |(_, a)| self.slice(a + 1, self.expr_end(a + 1)));
            let mut edits = vec![self.before(at, "=> "), self.sub(arrow, arrow, "{"), self.after(end, format!(" }} else {{ {} }}", rest))];
            if let Some((p, a)) = other.filter(|(p, _)| !self.is(*p, "_")) {
                // That arm is now part of this one.
                let last = self.expr_end(a + 1);
                edits.push(self.cut(p, if self.is(last + 1, ",") { last + 1 } else { last }));
            }
            out.push(Fix::suggested("move the condition into the arm: patterns have no guards", edits));
        }
    }

    /// `Ok(Some(x)) => e` is `Ok(v) => match v { Some(x) => e, _ => todo() }`.
    fn nested_pattern(&self, out: &mut Vec<Fix>) {
        let at = self.at;
        if self.any(at, &["."]) {
            let end = (at..).find(|i| !self.is(*i, ".")).unwrap() - 1;
            out.push(Fix::suggested("write `_`", vec![self.sub(at, end, "_")]));
            return;
        }
        let Some(arrow) = (at..self.toks.len()).find(|i| self.is(*i, "=>")) else { return };
        let end = if self.any(at + 1, &["(", "."]) { self.operand_end(at) } else { at };
        let (pat, body, v) = (self.slice(at, end), self.expr_end(arrow + 1), self.fresh("inner"));
        let wrap = |open: String, close: &str| vec![self.sub(at, end, v.clone()), self.before(arrow + 1, open), self.after(body, close)];
        if self.uident(at) {
            let edits = wrap(format!("match {} {{ {} => ", v, pat), ", _ => todo() }");
            out.push(Fix::suggested("match on the inner value: patterns do not nest", edits));
        } else if self.literal(at) {
            let edits = wrap(format!("if {} == {} {{ ", v, pat), " } else { todo() }");
            out.push(Fix::suggested("compare the inner value: patterns have no literals", edits));
        }
    }

    /// `match x { 0 => a, 1 => b, _ => c }` is `if x == 0 { a } else if x == 1 { b } else { c }`.
    fn if_chain(&self, head: usize, open: usize) -> Option<Fix> {
        let (scrut, close) = (self.slice(head + 1, open - 1), self.close_of(open)?);
        let (mut edits, mut i, mut from, mut whole) = (vec![], open + 1, self.toks[head].span.start, false);
        while i < close && !whole {
            let arrow = (i + 1..close).find(|j| self.is(*j, "=>"))?;
            let test = if arrow == i + 1 && (self.is(i, "_") || self.ident(i)) {
                whole = true;
                String::new()
            } else {
                let mut tests = vec![];
                for alt in self.slice(i, arrow - 1).split('|') {
                    let alt = alt.trim();
                    alt.starts_with(['"', '-', 't', 'f', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9']).then_some(())?;
                    tests.push(match alt {
                        "true" => scrut.to_string(),
                        "false" => format!("!({})", scrut),
                        _ => format!("{} == {}", scrut, alt),
                    });
                }
                format!("if {}", tests.join(" || "))
            };
            let lead = if i == open + 1 { "" } else { " else " };
            edits.push(Edit::replace(Span::new(from, self.toks[arrow].span.end), format!("{}{}", lead, test).trim_end().to_string()));
            let end = Some(self.expr_end(arrow + 1)).filter(|e| *e < close && self.starts(arrow + 1))?;
            if !(self.is(arrow + 1, "{") && self.close_of(arrow + 1) == Some(end)) {
                edits.push(self.before(arrow + 1, "{ "));
                edits.push(self.after(end, " }"));
            }
            from = self.toks[end].span.end;
            i = if self.is(end + 1, ",") { end + 2 } else { end + 1 };
        }
        edits.push(Edit::replace(Span::new(from, self.toks[close].span.end), if whole { "" } else { " else { todo() }" }));
        Some(Fix::suggested("compare with `if`: patterns are variants only", edits))
    }

    /// An operand has just ended, and what follows is not something that may follow one.
    fn after_operand(&self, want: Want, out: &mut Vec<Fix>) {
        let (at, t, last) = (self.at, self.text(self.at), self.at - 1);
        let start = self.operand(last);
        if self.ident(at) || self.uident(at) {
            if let Some(fix) = number(self.src, self.toks[at].span, &self.toks[..at]) {
                out.push(fix);
            }
        }
        match t {
            "and" => out.push(Fix::safe("write `&&`", vec![self.sub(at, at, "&&")])),
            "or" => out.push(Fix::safe("write `||`", vec![self.sub(at, at, "||")])),
            "is" | "eq" => out.push(Fix::safe("write `==`", vec![self.sub(at, at, "==")])),
            "&" => out.push(Fix::suggested("write `&&`", vec![self.sub(at, at, "&&")])),
            "|" if !self.is(at + 1, ">") => out.push(Fix::suggested("write `||`", vec![self.sub(at, at, "||")])),
            // `x |> f`, `x |> f(y)`, `x |> f(y, _)`
            "|" if self.ident(at + 2) || self.uident(at + 2) => {
                let (from, to) = (self.expr_start(last), self.operand_end(at + 2));
                let value = self.slice(from, last);
                let hole = (at + 2..to).find(|i| self.is(*i, "_"));
                let call = match (hole, self.open_of(to).filter(|_| self.is(to, ")"))) {
                    (Some(h), _) => format!(
                        "{}{}{}",
                        &self.src[self.toks[at + 2].span.start..self.toks[h].span.start],
                        value,
                        &self.src[self.toks[h].span.end..self.toks[to].span.end]
                    ),
                    (None, Some(open)) => {
                        let rest = if open + 1 == to { "" } else { ", " };
                        format!("{}{}{}{}", self.slice(at + 2, open), value, rest, self.slice(open + 1, to))
                    }
                    (None, None) => format!("{}({})", self.slice(at + 2, to), value),
                };
                out.push(Fix::suggested("write it as a call: there is no `|>`", vec![self.sub(from, to, call)]));
            }
            "%" | "mod" | "rem" => {
                let mut a = start;
                while self.any(a - 1, &["*", "/"]) {
                    a = self.operand(a - 2);
                }
                let b = self.operand_end(at + 1);
                let (lhs, rhs) = (self.slice(a, last), self.slice(at + 1, b));
                let edits = vec![self.before(a, "("), self.sub(at, at, format!("- {} / {} *", lhs, rhs)), self.after(b, ")")];
                out.push(Fix::suggested("spell out the remainder: there is no `%`", edits));
            }
            "as" if self.uident(at + 1) || self.ident(at + 1) => out.push(Fix::suggested("remove the cast", vec![self.cut(at, at + 1)])),
            ":" if self.is(at + 1, ":") && self.toks[at].span.end == self.toks[at + 1].span.start => {
                out.push(Fix::safe("write `.`", vec![self.sub(at, at + 1, ".")]))
            }
            "!" => out.push(Fix::safe("remove `!`", vec![Edit::delete(self.toks[at].span)])),
            "[" if !self.opens_line(at) => {
                if let Some(close) = self.close_of(at) {
                    let get = |a: &str, b: &str| vec![self.before(start, a), self.sub(at, at, ", "), self.sub(close, close, b)];
                    out.push(Fix::suggested("use `list.get`, which gives an `Option`", get("list.get(", ")")));
                    let edits = get("(match list.get(", ") { Some(x) => x, None => todo() })");
                    out.push(Fix::suggested("use `list.get`, and decide what happens past the end", edits));
                }
            }
            "=" if matches!(want, Want::Body(_)) => out.push(Fix::safe("write `==`", vec![self.sub(at, at, "==")])),
            "=" if want == Want::End && self.ident(last) && self.statement(last) == last => self.assignment(last, out),
            "=" if want == Want::End => {
                let end = self.expr_end(at + 1);
                out.push(Fix::suggested("leave a hole: nothing is mutable, so build a new value", vec![self.sub(self.statement(last), end, "todo()")]))
            }
            ":" if want == Want::End && self.ident(last) => {
                if self.any(last - 1, &["{"]) {
                    let fields = self.fields(last - 1).unwrap_or_default();
                    if let Some((name, _)) = self.record(|_, f| f.len() == fields.len() && f.iter().all(|x| fields.contains(x))) {
                        out.push(Fix::safe(format!("name the record: `{} {{ .. }}`", name), vec![self.before(last - 1, format!("{} ", name))]));
                    }
                }
                out.push(Fix::suggested("add `let`", vec![self.before(last, "let ")]));
            }
            ":" | "=" if want == Want::Punct(")") && self.ident(last) => {
                let call = self.open_at(at).last().copied().unwrap_or(0);
                if call > 0 && self.uident(call - 1) && t == ":" {
                    if let Some(close) = self.close_of(call) {
                        out.push(Fix::suggested("write a record literal", vec![self.sub(call, call, " { "), self.sub(close, close, " }")]));
                    }
                }
                out.push(Fix::suggested("remove the name: arguments go by position", vec![self.cut(last, at)]))
            }
            "=>" | "->" => {
                let end = self.expr_end(at + 1);
                out.push(Fix::suggested("leave a hole: there are no closures, so name a fn and call it", vec![self.sub(start, end, "todo()")]))
            }
            "," if want == Want::Punct(")") => {
                if let Some(open) = self.open_at(at).last().filter(|o| !self.ends(**o - 1)) {
                    if let Some(close) = self.close_of(*open) {
                        out.push(Fix::suggested("make it a list: there are no tuples", vec![self.sub(*open, *open, "["), self.sub(close, close, "]")]));
                    }
                }
            }
            _ => {}
        }
        // `c ? a : b`, where the parser stops at `a`, or at the `:` if `a` starts with a sign
        let level = |i: usize| self.open_at(i).len() == self.open_at(at).len();
        let mark = if t == ":" { (self.statement(last)..at).rev().find(|i| self.is(*i, "?") && level(*i)) } else { Some(last).filter(|l| self.is(*l, "?")) };
        if let Some(mark) = mark.filter(|_| t == ":" || self.starts(at)) {
            let end = self.expr_end(if t == ":" { at + 1 } else { at });
            if let Some(colon) = (at..=end).find(|i| self.is(*i, ":") && level(*i)) {
                let edits = vec![
                    self.before(self.expr_start(mark - 1), "if "),
                    self.sub(mark, mark, if self.toks[mark].span.end == self.toks[mark + 1].span.start { "{ " } else { "{" }),
                    self.sub(colon, colon, "} else {"),
                    self.after(end, " }"),
                ];
                out.push(Fix::safe("write `if c { a } else { b }`", edits));
            }
        }
    }

    /// The parts of a fn, type, rule or test around its body, and the braces of `if` and `else`.
    fn header(&self, want: Want, out: &mut Vec<Fix>) {
        let (at, t) = (self.at, self.text(self.at));
        let prev = self.text(at - 1);
        // After a type: `Int?`, `Int[]`, `List[Int]`
        if (self.uident(at - 1) || prev == ">") && !matches!(want, Want::End | Want::Value) {
            let ty = (PAD..at).rev().find(|i| self.uident(*i) && !self.any(i - 1, &["<", ","])).unwrap_or(at - 1);
            if t == "?" {
                out.push(Fix::safe("write `Option<T>`", vec![self.before(ty, "Option<"), self.sub(at, at, ">")]));
            }
            if t == "[" && self.is(at + 1, "]") {
                out.push(Fix::safe("write `List<T>`", vec![self.before(ty, "List<"), self.sub(at, at + 1, ">")]));
            }
            if matches!(t, "[" | "(") && matches!(prev, "List" | "Option" | "Result") {
                if let Some(close) = self.close_of(at) {
                    out.push(Fix::safe("write type arguments in `<>`", vec![self.sub(at, at, "<"), self.sub(close, close, ">")]));
                }
            }
        }
        if t == "<" && !matches!(want, Want::Value) {
            if let Some(end) = (at..self.toks.len()).find(|i| self.is(*i, ">")) {
                out.push(Fix::suggested("remove the type parameters: there are no user generics", vec![Edit::delete(self.span(at, end))]));
            }
        }
        match want {
            Want::Punct("->") => {
                if matches!(t, ":" | "=>" | "=" | "~>") {
                    let glued = self.toks[at - 1].span.end == self.toks[at].span.start;
                    out.push(Fix::safe("write `->`", vec![self.sub(at, at, if glued { " ->" } else { "->" })]));
                }
                if self.uident(at) {
                    out.push(Fix::safe("add `->`", vec![self.before(at, "-> ")]));
                }
                if t == "uses" {
                    if let Some(close) = self.close_of(at + 1).filter(|c| self.is(c + 1, "->")) {
                        let ty_end = self.type_end(close + 2);
                        let clause = format!(" {}", self.slice(at, close));
                        out.push(Fix::safe("put the return type before `uses`", vec![self.cut(at, close), self.after(ty_end, clause)]));
                    }
                }
                // The checker corrects the type if the body says otherwise.
                out.push(Fix::suggested("add the return type", vec![self.after(at - 1, " -> Unit")]));
            }
            Want::Punct("(") => out.push(Fix::safe("add `()`", vec![self.after(at - 1, "()")])),
            Want::Punct("=") => {
                if matches!(t, "==" | ":" | "=>" | "->") {
                    out.push(Fix::safe("write `=`", vec![self.sub(at, at, "=")]));
                }
                if t == "<" && self.is(at + 1, "-") {
                    out.push(Fix::safe("write `=`", vec![self.sub(at, at + 1, "=")]));
                }
                if matches!(t, "{" | "|") || self.uident(at) {
                    out.push(Fix::safe("add `=`", vec![self.before(at, "= ")]));
                }
                if t == ";" {
                    out.push(Fix::suggested("leave a hole for the value", vec![self.before(at, " = todo()")]));
                }
                if self.is(at - 2, "type") && (self.eof(at) || self.any(at, ITEMS)) {
                    let name = self.text(at - 1);
                    out.push(match name {
                        "Int" | "Bool" | "Text" | "Unit" => Fix::safe(format!("remove it: `{}` is built in", name), vec![self.cut(at - 2, at - 1)]),
                        _ => Fix::suggested("give it one variant", vec![self.after(at - 1, format!(" = {}", name))]),
                    });
                }
            }
            Want::Punct(":") => {
                if matches!(t, "=" | "->" | "=>") {
                    out.push(Fix::safe("write `:`", vec![self.sub(at, at, ":")]));
                }
                if t == "," && self.uident(at + 1) && !self.any(at + 2, &["{", "(", "."]) {
                    out.push(Fix::suggested("write `:`", vec![self.sub(at, at, ":")]));
                }
                let literal = self.open_at(at).last().is_some_and(|o| self.is(*o, "{") && self.uident(o - 1));
                if literal && matches!(t, "," | "}") {
                    out.push(Fix::safe("name the value too", vec![self.after(at - 1, format!(": {}", prev))]));
                } else if self.uident(at) || self.ident(at) || self.any(at, &["forbid", "states"]) {
                    out.push(Fix::safe("add `:`", vec![self.after(at - 1, ":")]));
                } else if matches!(t, "," | ")" | "}") {
                    out.push(Fix::suggested("add the type", vec![self.after(at - 1, ": Int")]));
                }
            }
            Want::Punct("{") if prev == "uses" => {
                if let Some(close) = self.close_of(at).filter(|_| matches!(t, "(" | "[")) {
                    out.push(Fix::safe("write `uses {..}`", vec![self.sub(at, at, "{"), self.sub(close, close, "}")]));
                } else if self.ident(at) {
                    let end = (at..).step_by(2).find(|i| !(self.is(i + 1, ",") && self.ident(i + 2))).unwrap();
                    out.push(Fix::safe("write `uses {..}`", vec![self.before(at, "{"), self.after(end, "}")]));
                }
            }
            Want::Punct("{") if prev == "else" => {
                out.push(Fix::safe("put the branch in braces", vec![self.before(at, "{ "), self.after(self.expr_end(at), " }")]))
            }
            Want::Punct("{") if self.any(at, &["with", "of", "on"]) => out.push(Fix::safe(format!("write `{{` for `{}`", t), vec![self.sub(at, at, "{")])),
            Want::Kw("else") => self.missing_else(out),
            Want::Kw("effect") => out.push(Fix::safe("add `effect`", vec![self.before(at, "effect ")])),
            Want::Body("after `if` condition") => self.then_branch(out),
            Want::Body("to start the function body") => self.fn_body(out),
            Want::Body(_) if t == "=" || t == ":" => out.push(Fix::safe(format!("remove `{}`", t), vec![self.cut(at, at)])),
            _ => {}
        }
        // A struct-like variant: `Circle { radius: Int }`
        if want == Want::Item && t == "{" && self.uident(at - 1) && self.any(at - 2, &["=", "|"]) {
            if let Some(close) = self.close_of(at) {
                let types: Vec<&str> = (at..close).filter(|i| self.is(*i, ":")).map(|i| self.slice(i + 1, self.type_end(i + 1))).collect();
                let gap = Span::new(self.toks[at - 1].span.end, self.toks[close].span.end);
                let text = if types.is_empty() { String::new() } else { format!("({})", types.join(", ")) };
                out.push(Fix::safe("write the values by position", vec![Edit::replace(gap, text)]));
            }
        }
    }

    /// The last token of the type that starts at `i`.
    fn type_end(&self, i: usize) -> usize {
        if !self.is(i + 1, "<") {
            return i;
        }
        let mut depth = 0;
        for j in i + 1..self.toks.len() {
            match self.text(j) {
                "<" => depth += 1,
                ">" => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return j;
            }
        }
        i
    }

    fn missing_else(&self, out: &mut Vec<Fix>) {
        let (at, t) = (self.at, self.text(self.at));
        if matches!(t, "elif" | "elsif" | "elseif") {
            out.push(Fix::safe("write `else if`", vec![self.sub(at, at, "else if")]));
        }
        if t == ";" && self.is(at + 1, "else") {
            out.push(Fix::safe("remove the `;`", vec![self.cut(at, at)]));
        }
        if matches!(t, "otherwise" | "default") {
            out.push(Fix::safe("write `else`", vec![self.sub(at, at, "else")]));
        }
        let ends = self.any(at, &["}", ";", ")", ",", "]"]) || self.eof(at);
        let semi = if ends { "" } else { ";" };
        out.push(Fix::suggested("add an `else` that does nothing", vec![self.after(at - 1, format!(" else {{ () }}{}", semi))]));
        let rest = if t == ";" { at + 1 } else { at };
        if let Some(outer) = self.open_at(at).last().and_then(|o| self.close_of(*o)).filter(|c| *c > rest && !matches!(t, "}" | ")" | ",")) {
            let mut edits = vec![self.after(at - 1, " else {"), self.after(outer - 1, " }")];
            if t == ";" {
                edits.push(self.cut(at, at));
            }
            out.push(Fix::suggested("put the rest of the block in an `else`", edits));
        }
        out.push(Fix::suggested("add an `else` with a hole", vec![self.after(at - 1, format!(" else {{ todo() }}{}", semi))]));
    }

    /// `if c then a else b`, `if (c) a else b`, `if c: a`
    fn then_branch(&self, out: &mut Vec<Fix>) {
        let (at, word) = (self.at, self.any(self.at, &["then", ":", "=>"]));
        let first = if word { at + 1 } else { at };
        if self.eof(first) || !word && !self.starts(at) {
            return;
        }
        let Some(els) = (first..=self.expr_end(first) + 1).find(|i| self.is(*i, "else")) else {
            let end = self.expr_end(first);
            let open = if word { self.sub(at, at, "{") } else { self.before(at, "{ ") };
            out.push(Fix::suggested("put the branch in braces and add an `else`", vec![open, self.after(end, " } else { () }")]));
            return;
        };
        let mut edits = vec![if word { self.sub(at, at, "{") } else { self.before(at, "{ ") }, self.before(els, "} ")];
        if !self.any(els + 1, &["{", "if"]) {
            edits.push(self.before(els + 1, "{ "));
            edits.push(self.after(self.expr_end(els + 1), " }"));
        }
        out.push(Fix::safe("put the branches in braces", edits));
    }

    fn fn_body(&self, out: &mut Vec<Fix>) {
        let (at, t) = (self.at, self.text(self.at));
        let contract = self.toks[..at].iter().rev().find_map(|t| match t.tok {
            Tok::Kw(k @ ("requires" | "ensures")) => Some(k),
            Tok::Kw("fn") => Some(""),
            _ => None,
        });
        match t {
            ";" => out.push(Fix::suggested("add a body with a hole", vec![Edit::replace(self.toks[at].span, " { todo() }")])),
            "=" | "=>" => {
                let end = self.expr_end(at + 1);
                let mut edits = vec![self.sub(at, at, "{"), self.after(end, " }")];
                if self.is(end + 1, ";") {
                    edits.push(self.cut(end + 1, end + 1));
                }
                out.push(Fix::safe("put the body in braces", edits));
            }
            "," if contract.is_some_and(|c| !c.is_empty()) => {
                if self.any(at + 1, &["requires", "ensures", "{"]) {
                    out.push(Fix::safe("remove the `,`", vec![self.cut(at, at)]));
                } else {
                    let (kw, gap) = (contract.unwrap(), Span::new(self.toks[at - 1].span.end, self.toks[at + 1].span.start));
                    let like = (0..at).rev().find(|i| self.is(*i, kw)).unwrap();
                    let text = format!("{}{} ", self.gap_like(like), kw);
                    out.push(Fix::safe("give each contract its own clause", vec![Edit::replace(gap, text)]));
                }
            }
            "uses" => {
                // It comes before the contracts.
                let arrow = (0..at).rev().find(|i| self.is(*i, "->"));
                if let (Some(arrow), Some(close)) = (arrow, self.close_of(at + 1)) {
                    let clause = format!(" {}", self.slice(at, close));
                    out.push(Fix::safe("put `uses` before the contracts", vec![self.after(self.type_end(arrow + 1), clause), self.cut(at, close)]));
                }
            }
            "effects" | "with" | "using" | "use" | "performs" | "effect" | "needs" => out.push(Fix::safe("write `uses`", vec![self.sub(at, at, "uses")])),
            "require" | "pre" | "precondition" | "where" | "when" | "assume" => out.push(Fix::safe("write `requires`", vec![self.sub(at, at, "requires")])),
            "ensure" | "post" | "postcondition" | "returns" | "guarantees" => out.push(Fix::safe("write `ensures`", vec![self.sub(at, at, "ensures")])),
            _ => {}
        }
        if self.eof(at) || self.any(at, ITEMS) || matches!(self.toks[at].tok, Tok::Doc(_)) {
            out.push(Fix::suggested("add a body with a hole", vec![self.after(at - 1, " { todo() }")]));
        }
        if let Some(open) = (at..self.toks.len()).take_while(|i| !self.any(*i, ITEMS)).find(|i| self.is(*i, "{")).filter(|o| *o > at) {
            out.push(Fix::suggested(format!("remove `{}`", self.slice(at, open - 1)), vec![self.cut(at, open - 1)]));
        }
    }

    fn machine(&self, want: Want, out: &mut Vec<Fix>) {
        let (at, t) = (self.at, self.text(self.at));
        let Some(open) = self.open_at(at).last().copied().filter(|o| *o > 1 && self.is(o - 2, "machine")) else { return };
        let close = self.close_of(open).unwrap_or(self.toks.len() - 1);
        let names = |i: usize| (i..close).step_by(2).find(|j| !self.is(j + 1, ",")).unwrap_or(i);
        let states: Vec<&str> =
            if self.is(open + 1, "states") { (open + 2..=names(open + 2)).filter(|i| self.uident(*i)).map(|i| self.text(i)).collect() } else { vec![] };
        let line = (open + 1..at).rev().find(|i| self.any(*i, &["on", "never"])).unwrap_or(open);
        let (never, arrow) = (self.is(line, "never"), if self.is(line, "never") { "~>" } else { "->" });
        // One more line like `line`, but with these ends.
        let like = |from: &str, to: &str| {
            let head = if never { "never".to_string() } else { format!("on {}:", self.text(line + 1)) };
            format!("{}{} {} {} {}", self.gap_like(line), head, from, arrow, to)
        };
        self.machine_lists(want, line, close, &states, &like, out);
        match (want, t) {
            (Want::Kw("initial"), "state") => {
                let more = (at..close).step_by(2).take_while(|i| self.is(*i, "state") && self.uident(i + 1));
                let gap = |i: usize| Span::new(self.toks[i - 1].span.end, self.toks[i + 1].span.start);
                out.push(Fix::safe("list the states on one line", more.map(|i| Edit::replace(gap(i), ", ")).collect()))
            }
            // `transitions { .. }`
            (Want::Line, _) if self.ident(at) && self.is(at + 1, "{") => {
                if let Some(end) = self.close_of(at + 1) {
                    out.push(Fix::safe("remove the wrapper", vec![self.cut(at, at + 1), self.cut(end, end)]));
                }
            }
            (Want::Line, "{") => {
                if let Some(end) = self.close_of(at) {
                    out.push(Fix::suggested("remove the block: a transition has no body", vec![self.cut(at, end)]));
                }
            }
            (Want::Upper, "{") => {
                if let Some(end) = self.close_of(at) {
                    out.push(Fix::safe("remove the braces", vec![self.cut(at, at), self.cut(end, end)]));
                }
            }
            (Want::Upper, _) if self.ident(at) => {
                // Whoever writes one state in lower case writes them all so. An event may share its name with a state.
                let names_state = |i: &usize| self.ident(*i) && !self.is(i - 1, "on") && !self.is(i + 1, ":");
                let found: Vec<&str> = (open..close).filter(names_state).map(|i| self.text(i)).collect();
                let of_ours = |i: &usize| self.is(i - 1, ".") && self.is(i - 2, self.text(open - 1)) && found.contains(&self.text(*i));
                let all = (PAD..self.toks.len()).filter(|i| if (open..close).contains(i) { names_state(i) } else { of_ours(i) });
                let edits: Vec<Edit> = all.map(|i| self.sub(i, i, camel(self.text(i)))).collect();
                let clash = edits.iter().any(|e| !occurrences(self.src, &e.insert, 0).is_empty());
                let title = "write the states in UpperCamelCase";
                out.insert(0, if clash { Fix::suggested(title, edits) } else { Fix::safe(title, edits) });
            }
            (Want::Kw("states"), "state" | "State") => out.push(Fix::safe("write `states`", vec![self.sub(at, at, "states")])),
            (Want::Kw("states"), _) if self.uident(at) => out.push(Fix::safe("add `states`", vec![self.before(at, "states ")])),
            (Want::Kw("initial"), "start" | "init" | "begin" | "starts") => out.push(Fix::safe("write `initial`", vec![self.sub(at, at, "initial")])),
            (Want::Kw("initial"), "final") => {
                let end = names(at + 1);
                if self.is(end + 1, "initial") {
                    let edits = vec![self.sub(at, end, self.slice(end + 1, end + 2)), self.sub(end + 1, end + 2, self.slice(at, end))];
                    out.push(Fix::safe("put `initial` before `final`", edits));
                }
            }
            (Want::Kw("final"), "end" | "finals" | "terminal" | "accepting" | "accept") => {
                out.push(Fix::safe("write `final`", vec![self.sub(at, at, "final")]))
            }
            (Want::Line, "transition" | "event" | "when") if self.opens_line(at) => out.push(Fix::safe("write `on`", vec![self.sub(at, at, "on")])),
            (Want::Line, _) if self.ident(at) && self.is(at + 1, ":") => out.push(Fix::safe("add `on`", vec![self.before(at, "on ")])),
            (Want::Punct("~>"), "->" | "=>" | ",") if !(line..close).take(8).any(|i| self.is(i, "~>")) => {
                out.push(Fix::safe("write `~>`", vec![self.sub(at, at, "~>")]))
            }
            (Want::Punct("->"), "=>" | "~>" | ",") if !self.is(at + 2, "->") => out.push(Fix::safe("write `->`", vec![self.sub(at, at, "->")])),
            (Want::Punct(":"), _) if self.uident(at) => out.push(Fix::safe("add `:`", vec![self.after(at - 1, ":")])),
            (Want::Line, _) if !self.opens_line(at) && !self.any(at, &[",", "|", ";"]) => {
                let end = (at..close).find(|i| self.opens_line(i + 1) || i + 1 == close).unwrap_or(at);
                out.push(Fix::suggested("remove the rest of the line: a transition has no conditions", vec![self.cut(at, end)]));
            }
            _ => {}
        }
        // `A -> B: event`, `A -> B on event`
        if want == Want::Line
            && self.uident(at)
            && self.any(at + 1, &["->", "=>"])
            && self.uident(at + 2)
            && self.any(at + 3, &[":", "on"])
            && self.ident(at + 4)
        {
            let line = format!("on {}: {} -> {}", self.text(at + 4), t, self.text(at + 2));
            out.push(Fix::safe("write `on event: From -> To`", vec![self.sub(at, at + 4, line)]));
        }
        if want == Want::Kw("initial") && !states.is_empty() {
            out.push(Fix::suggested("start in the first state", vec![self.after(at - 1, format!("{}initial {}", self.gap_like(open + 1), states[0]))]));
        }
        if want == Want::Kw("final") && !states.is_empty() {
            let leaves = |s: &str| (open..close).any(|i| self.is(i, "on") && self.is(i + 3, s));
            let ends: Vec<&str> = states.iter().copied().filter(|s| !leaves(s)).collect();
            let line = |text: String| format!("{}{}", self.gap_like(open + 1), text);
            if ends.is_empty() {
                let (end, last) = (free(END, |n| occurrences(self.src, n, 0).is_empty()), states[states.len() - 1]);
                let listed = self.after(names(open + 2), format!(", {}", end));
                let lines = line(format!("final {}", end)) + &line(format!("on finish: {} -> {}", last, end));
                out.push(Fix::suggested("add a final state", vec![listed, self.after(at - 1, lines)]));
            } else {
                out.push(Fix::suggested("mark the states with no way out as final", vec![self.after(at - 1, line(format!("final {}", ends.join(", "))))]));
            }
        }
        if want == Want::Punct("{") || self.any(at, &[";", ",", ":", "=", "["]) {
            out.push(Fix::safe(format!("remove `{}`", t), vec![self.cut(at, at)]));
        }
    }

    /// Lines that say several things at once: `on e: A, B -> C`, `on e: A -> B; B -> C`, `never A ~> B, C`, `never A ~> _`.
    fn machine_lists(&self, want: Want, line: usize, close: usize, states: &[&str], like: &dyn Fn(&str, &str) -> String, out: &mut Vec<Fix>) {
        let at = self.at;
        let (never, first) = (self.is(line, "never"), if self.is(line, "never") { line + 1 } else { line + 3 });
        let arrow = (first..close).take_while(|i| self.uident(*i) || self.any(*i, &[",", "|", ";", "->", "~>", "_"])).find(|i| self.any(*i, &["->", "~>"]));
        let Some(arrow) = arrow.filter(|_| self.any(line, &["on", "never"])) else { return };
        let title = "give each one its own line";
        let sep = |i: usize| self.any(i, &[",", "|", ";"]);
        if at < arrow && sep(at) && self.uident(arrow + 1) {
            let froms: Vec<usize> = (first..arrow).filter(|i| self.uident(*i)).collect();
            if froms.len() > 1 && froms[0] == first {
                let lines: String = froms[1..].iter().map(|i| like(self.text(*i), self.text(arrow + 1))).collect();
                let edits = vec![Edit::delete(Span::new(self.toks[first].span.end, self.toks[arrow - 1].span.end)), self.after(arrow + 1, lines)];
                out.push(Fix::safe(title, edits));
            }
        }
        if want == Want::Line && sep(at) && at == arrow + 2 {
            let (mut edits, mut i) = (vec![], at);
            while sep(i) && self.uident(i + 1) {
                // With an arrow of its own it is a whole line, without one it is another end for this one.
                let whole = self.any(i + 2, &["->", "~>"]) && self.uident(i + 3);
                let (from, to) = if whole { (self.text(i + 1), self.text(i + 3)) } else { (self.text(first), self.text(i + 1)) };
                let last = if whole { i + 3 } else { i + 1 };
                edits.push(Edit::replace(Span::new(self.toks[i - 1].span.end, self.toks[last].span.end), like(from, to)));
                i = last + 1;
            }
            if !edits.is_empty() && (never || self.any(i - 2, &["->", "~>"])) {
                out.push(Fix::safe(title, edits));
            }
        }
        if want == Want::Upper && self.any(at, &["_", "*"]) {
            let (from, to) = (self.text(first), self.text(arrow + 1));
            let other = if at == first { to } else { from };
            // What is left for a final state is nothing.
            let ends = |s: &str| !never && at == first && (line..close).chain(0..line).any(|i| self.is(i, "final") && self.final_names(i).contains(&s));
            let rest: Vec<&str> = states.iter().copied().filter(|s| *s != other && !ends(s)).collect();
            if let (Some((head, more)), true) = (rest.split_first(), self.uident(arrow + 1) || at == arrow + 1) {
                let lines: String = more.iter().map(|s| if at == first { like(s, to) } else { like(from, s) }).collect();
                out.push(Fix::safe("write a line for every other state", vec![self.sub(at, at, *head), Edit::insert(self.toks[arrow + 1].span.end, lines)]));
            }
        }
    }
    fn final_names(&self, at: usize) -> Vec<&'a str> {
        (at + 1..self.toks.len()).step_by(2).take_while(|i| self.uident(*i) && (*i == at + 1 || self.is(i - 1, ","))).map(|i| self.text(i)).collect()
    }

    /// A missing or misspelt `,`, `;` or closing bracket.
    fn separator(&self, want: Want, out: &mut Vec<Fix>) {
        let (at, t) = (self.at, self.text(self.at));
        if at == PAD || self.eof(at) {
            return;
        }
        let fresh = self.opens_line(at);
        // Across a line break there is one way to read a missing separator.
        let add = |p: &str| {
            let (title, edits) = (format!("add `{}`", p), vec![self.after(at - 1, p)]);
            if fresh {
                Fix::safe(title, edits)
            } else {
                Fix::suggested(title, edits)
            }
        };
        match want {
            Want::End | Want::Punct(";") => {
                if t == "in" || t == "," {
                    out.push(Fix::suggested("write `;`", vec![self.sub(at, at, ";")]));
                }
                if self.starts(at) {
                    out.push(add(";"));
                }
                if matches!(t, ")" | "]" | ",") {
                    out.push(Fix::suggested(format!("remove `{}`", t), vec![self.cut(at, at)]));
                }
                if t == "}" {
                    out.push(Fix::safe("add `;`", vec![self.after(at - 1, ";")]));
                }
            }
            Want::Punct(p @ (")" | "]" | "}" | ">")) => {
                // Is the bracket never closed, or is this not where it should close?
                let open = self.open_at(at).last().copied().unwrap_or(0);
                let closed = self.close_of(open).is_some_and(|c| self.is(c, p));
                if !closed && self.any(at, &[";", "}", "=>", "{"]) {
                    let inner: Vec<usize> = self.open_at(at).into_iter().rev().take_while(|o| !self.is(*o, "{")).collect();
                    let closers = self.closers(&inner.into_iter().rev().collect::<Vec<_>>());
                    out.push(Fix::suggested(format!("add `{}`", closers), vec![self.after(at - 1, closers)]));
                }
                if matches!(t, ";" | "|") {
                    out.push(Fix::safe("write `,`", vec![self.sub(at, at, ",")]));
                }
                if t == "," && self.is(at + 1, p) {
                    out.push(Fix::safe("remove the trailing `,`", vec![self.cut(at, at)]));
                }
                if self.starts(at) || t == "_" || t == "|" {
                    out.push(add(","));
                }
                if t == "=" {
                    let end = self.expr_end(at + 1);
                    out.push(Fix::suggested("remove the default value", vec![self.cut(at, end)]));
                }
            }
            _ => {}
        }
    }

    /// Blunt, but one of these gets the parser past anything: put in what it asked for, drop what it found, or
    /// replace more and more of the surroundings with a hole.
    fn last_resort(&self, want: Want, out: &mut Vec<Fix>) {
        let at = self.at;
        let item = (0..at).rev().find(|i| self.any(*i, ITEMS) && self.opens_line(*i));
        let starts = |i: usize| self.opens_line(i) && (self.any(i, ITEMS) || matches!(self.toks[i].tok, Tok::Doc(_)));
        // An item that stands where more of the last one should be is not the one to remove.
        let next = (at..self.toks.len()).find(|i| self.eof(*i) || if *i == at { want != Want::Item && self.any(at, ITEMS) } else { starts(*i) });
        if let Want::Punct(t) | Want::Kw(t) = want {
            let gap = if t.len() > 1 && t.starts_with(char::is_alphabetic) || matches!(t, "{" | "=" | "=>" | "->") { " " } else { "" };
            out.push(Fix::blunt(format!("add `{}`", t), vec![self.after(at - 1, format!("{}{}", gap, t))]));
        }
        if !self.eof(at) && !self.any(at, ITEMS) {
            out.push(Fix::blunt(format!("remove `{}`", self.text(at)), vec![self.cut(at, at)]));
        }
        let open = self.open_at(at);
        if let Some(o) = open.last().copied().filter(|_| !matches!(want, Want::Type | Want::Upper | Want::Line)) {
            let from = if self.any(at - 1, &[",", ";", "{", "(", "[", "=>", "="]) { at } else { self.expr_start(at - 1) };
            let to = if self.ends(at - 1) || self.starts(at) || self.any(at, KEYWORDS) { self.expr_end(at) } else { at };
            if from > o && to >= from && !self.eof(to) {
                out.push(Fix::blunt("leave a hole", vec![self.sub(from, to, "todo()")]));
            }
        }
        let body = open.iter().find(|o| self.is(**o, "{") && item.is_some_and(|i| **o > i && self.any(i, &["fn", "test"])));
        if let Some((o, c)) = body.and_then(|o| Some((*o, self.close_of(*o)?))) {
            out.push(Fix::blunt("leave a hole for the body", vec![self.sub(o, c, "{ todo() }")]));
        }
        let last = next.map_or(at, |n| n - 1);
        // Losing one line of a machine is better than losing the machine.
        if let Some(m) = open.last().copied().filter(|o| self.is(o - 2, "machine")) {
            let starts = |i: &usize| self.any(*i, &["on", "never"]);
            let line = if want == Want::Line { Some(at) } else { (m..at).rev().find(starts) };
            let end = (at + 1..=last).find(|i| starts(i) || self.is(*i, "}"));
            if let (Some(line), Some(end)) = (line, end) {
                out.push(Fix::blunt("remove the line", vec![self.cut(line, end - 1)]));
            }
        }
        let from = if want == Want::Item { at } else { item.unwrap_or(at) };
        if from <= last {
            out.push(Fix::blunt("remove it, up to the next item", vec![self.cut(from, last)]));
        }
    }
}
