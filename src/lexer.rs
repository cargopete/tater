//! Lexer: source text -> tokens with byte spans.

use crate::diag::{Diag, Edit, Fix, Span};
use crate::repair;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Int(i64),
    Str(String),
    Ident(String),
    UIdent(String),
    Kw(&'static str),
    Doc(String),
    Punct(&'static str),
    Eof,
}

impl Tok {
    pub fn describe(&self) -> String {
        match self {
            Tok::Int(i) => format!("integer `{}`", i),
            Tok::Str(_) => "string literal".into(),
            Tok::Ident(s) | Tok::UIdent(s) => format!("`{}`", s),
            Tok::Kw(k) => format!("keyword `{}`", k),
            Tok::Doc(_) => "doc comment".into(),
            Tok::Punct(p) => format!("`{}`", p),
            Tok::Eof => "end of file".into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

pub const KEYWORDS: &[&str] = &[
    "type", "fn", "tool", "uses", "requires", "ensures", "machine", "states", "initial", "final", "on", "never", "rule", "forbid", "effect", "in", "test",
    "let", "if", "else", "match", "true", "false",
];

pub const PUNCT: &[&str] = &[
    "~>", "->", "=>", "==", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "<", ">", "!", "=", "(", ")", "{", "}", "[", "]", ",", ":", ";", ".", "?", "|",
    "_",
];

/// Characters other languages use as operators. They reach the parser as `Punct`, because only the parser knows the
/// operands and so can say what to write instead.
pub const FOREIGN: &[&str] = &["%", "^", "&", "@"];

/// The tokens, or the first lexical error.
pub fn lex(src: &str) -> Result<Vec<Token>, Diag> {
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        if src[i..].starts_with("///") {
            let end = src[i..].find('\n').map(|n| i + n).unwrap_or(src.len());
            out.push(Token { tok: Tok::Doc(src[i + 3..end].trim().to_string()), span: Span::new(start, end) });
            i = end;
            continue;
        }
        if src[i..].starts_with("//") || src[i..].starts_with("/*") {
            return Err(repair::comment(src, i, &out));
        }
        if src[i..].starts_with("#|") {
            let mut text = String::new();
            loop {
                i += 2;
                let end = src[i..].find('\n').map(|n| i + n).unwrap_or(src.len());
                text.push_str(src[i..end].strip_suffix('\r').unwrap_or(&src[i..end]));
                i = end;
                let mut next = (end + 1).min(bytes.len());
                while next < bytes.len() && matches!(bytes[next], b' ' | b'\t') {
                    next += 1;
                }
                if !src[next..].starts_with("#|") {
                    break;
                }
                text.push('\n');
                i = next;
            }
            out.push(Token { tok: Tok::Str(text), span: Span::new(start, i) });
            continue;
        }
        if c.is_ascii_digit() {
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            let (text, span) = (&src[start..i], Span::new(start, i));
            let v: i64 = text.parse().map_err(|_| {
                let fix = Fix::suggested("use the largest Int", vec![Edit::replace(span, i64::MAX.to_string())]);
                Diag::error("E0105", span, format!("integer literal `{}` does not fit in 64 bits", text), vec![fix])
            })?;
            out.push(Token { tok: Tok::Int(v), span });
            continue;
        }
        if c == b'"' {
            i += 1;
            let mut s = String::new();
            loop {
                if i >= bytes.len() || bytes[i] == b'\n' {
                    return Err(repair::open_string(src, Span::new(start, i)));
                }
                let ch = src[i..].chars().next().unwrap();
                if ch == '"' {
                    i += 1;
                    break;
                }
                if ch == '\\' && i + 1 < bytes.len() {
                    let e = bytes[i + 1];
                    s.push(match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'"' => '"',
                        b'\\' => '\\',
                        _ => return Err(repair::escape(src, i)),
                    });
                    i += 2;
                    continue;
                }
                s.push(ch);
                i += ch.len_utf8();
            }
            out.push(Token { tok: Tok::Str(s), span: Span::new(start, i) });
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let text = &src[start..i];
            let span = Span::new(start, i);
            if text == "_" {
                out.push(Token { tok: Tok::Punct("_"), span });
            } else if let Some(k) = KEYWORDS.iter().find(|k| **k == text) {
                out.push(Token { tok: Tok::Kw(k), span });
            } else if c.is_ascii_uppercase() {
                if text.contains('_') {
                    return Err(repair::case(src, span, &out, format!("type name `{}` must be UpperCamelCase without `_`", text)));
                }
                out.push(Token { tok: Tok::UIdent(text.to_string()), span });
            } else {
                if text.chars().any(|ch| ch.is_ascii_uppercase()) {
                    return Err(repair::case(src, span, &out, format!("value name `{}` must be snake_case", text)));
                }
                out.push(Token { tok: Tok::Ident(text.to_string()), span });
            }
            continue;
        }
        if let Some(p) = PUNCT.iter().chain(FOREIGN).find(|p| src[i..].starts_with(**p)) {
            i += p.len();
            out.push(Token { tok: Tok::Punct(p), span: Span::new(start, i) });
            continue;
        }
        return Err(repair::stray(src, i, &out));
    }
    out.push(Token { tok: Tok::Eof, span: Span::at(src.len()) });
    Ok(out)
}
