//! Single-file language server. Full synchronization keeps checker spans tied to one snapshot.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{self, BufRead, Read, Write};
use tato::ast::Item;
use tato::diag::{Applicability, Diag, Span};
use tato::lexer::{lex, Tok, Token};

fn read(input: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        if line.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("Content-Length") {
                length = value.trim().parse::<usize>().ok();
            }
        }
    }
    let n = length.ok_or(io::ErrorKind::InvalidData)?;
    let mut body = Vec::new();
    std::io::Read::take(input, n as u64).read_to_end(&mut body)?;
    Ok(Some(serde_json::from_slice(&body)?))
}

fn send(out: &mut impl Write, msg: Value) -> io::Result<()> {
    let body = msg.to_string();
    write!(out, "Content-Length: {}\r\n\r\n{}", body.len(), body)?;
    out.flush()
}

pub fn serve(mut input: impl BufRead, mut out: impl Write) -> io::Result<u8> {
    let mut docs = HashMap::new();
    let mut shutdown = false;
    while let Some(msg) = read(&mut input)? {
        let method = msg["method"].as_str().unwrap_or_default();
        let p = &msg["params"];
        let doc = &p["textDocument"];
        let uri = doc["uri"].as_str().unwrap_or_default();
        if method == "exit" {
            return Ok(u8::from(!shutdown));
        }
        if msg.get("id").is_none() {
            if shutdown {
                continue;
            }
            let diagnostics = match method {
                "textDocument/didOpen" | "textDocument/didChange" => {
                    let text = if method.ends_with("didOpen") {
                        &doc["text"]
                    } else {
                        let Some(change) = p["contentChanges"].as_array().and_then(|a| a.last()) else { continue };
                        &change["text"]
                    };
                    let Some(src) = text.as_str() else { continue };
                    let snapshot = Document::new(src);
                    let result: Vec<_> = snapshot.errors.iter().map(|d| snapshot.diagnostic(uri, d)).collect();
                    docs.insert(uri.to_owned(), snapshot);
                    result
                }
                "textDocument/didClose" => {
                    docs.remove(uri);
                    Vec::new()
                }
                _ => continue,
            };
            let mut params = json!({"uri":uri,"diagnostics":diagnostics});
            if doc["version"].is_number() {
                params["version"] = doc["version"].clone();
            }
            send(&mut out, json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":params}))?;
            continue;
        }
        let result = match method {
            _ if shutdown => Err((-32600, "Server shut down")),
            "initialize" => Ok(json!({"capabilities":{
                "textDocumentSync":1,"hoverProvider":true,"definitionProvider":true,
                "documentSymbolProvider":true,"documentFormattingProvider":true,
                "codeActionProvider":true,"renameProvider":true
            }})),
            "shutdown" => {
                shutdown = true;
                Ok(Value::Null)
            }
            _ if method.starts_with("textDocument/") => match docs.get(uri) {
                Some(d) => d.request(method, uri, p),
                None => Err((-32602, "Document is not open")),
            },
            _ => Err((-32601, "Method not found")),
        };
        let mut reply = json!({"jsonrpc":"2.0","id":msg["id"]});
        match result {
            Ok(value) => reply["result"] = value,
            Err((code, message)) => reply["error"] = json!({"code":code,"message":message}),
        }
        send(&mut out, reply)?;
    }
    Ok(0)
}

struct Symbol {
    name: String,
    span: Span,
    kind: u8,
    signature: String,
}

struct Document {
    src: String,
    lines: Vec<usize>,
    errors: Vec<Diag>,
    tokens: Vec<Token>,
    symbols: Vec<Symbol>,
}

impl Document {
    fn new(src: &str) -> Self {
        let (items, errors) = tato::check_source(src);
        let mut symbols = Vec::new();
        for item in items.unwrap_or_default() {
            let (name, span, kind, signature) = match item {
                Item::Fn(f) => {
                    let params = f.params.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect::<Vec<_>>().join(", ");
                    let keyword = if f.tool { "tool" } else { "fn" };
                    let effects = f.declared_effects().join(", ");
                    let signature = format!("{keyword} {}({params}) -> {} uses {{{effects}}}", f.name, f.ret);
                    (f.name, f.name_span, 12, signature)
                }
                Item::Type(t) => (t.name.clone(), t.name_span, 23, format!("type {}", t.name)),
                Item::Machine(m) => (m.name.clone(), m.name_span, 5, format!("machine {}", m.name)),
                Item::Test(t) => (t.name, t.span, 6, "test".into()),
                Item::Rule(r) => (r.name, r.span, 13, "rule".into()),
            };
            symbols.push(Symbol { name, span, kind, signature });
        }
        let lines = std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect();
        Self { src: src.into(), lines, errors, tokens: lex(src).unwrap_or_default(), symbols }
    }

    // Checker spans are bytes. LSP defaults to UTF-16 code units within each line.
    fn pos(&self, byte: usize) -> Value {
        let line = self.lines.partition_point(|&i| i <= byte) - 1;
        let column = self.src[self.lines[line]..byte].encode_utf16().count();
        json!({"line":line,"character":column})
    }

    fn range(&self, span: Span) -> Value {
        json!({"start":self.pos(span.start),"end":self.pos(span.end)})
    }

    fn offset(&self, pos: &Value) -> Option<usize> {
        let start = *self.lines.get(pos["line"].as_u64()? as usize)?;
        let mut left = pos["character"].as_u64()? as usize;
        let mut byte = start;
        for c in self.src[start..].chars() {
            if left == 0 || matches!(c, '\r' | '\n') {
                break;
            }
            left = left.checked_sub(c.len_utf16())?;
            byte += c.len_utf8();
        }
        Some(byte)
    }

    fn diagnostic(&self, uri: &str, d: &Diag) -> Value {
        let notes: Vec<_> = d.notes.iter().map(|(message, span)| json!({"message":message,"location":{"uri":uri,"range":self.range(*span)}})).collect();
        json!({"source":"tato","severity":1,"code":d.code,"message":d.message,"range":self.range(d.span),"relatedInformation":notes})
    }

    fn actions(&self, uri: &str, p: &Value) -> Value {
        if p["context"]["only"].as_array().is_some_and(|kinds| !kinds.iter().any(|k| k == "quickfix")) {
            return json!([]);
        }
        let start = self.offset(&p["range"]["start"]).unwrap_or(0);
        let end = self.offset(&p["range"]["end"]).unwrap_or(self.src.len());
        let mut actions = Vec::new();
        for d in &self.errors {
            if d.span.end < start || d.span.start > end {
                continue;
            }
            for fix in &d.fixes {
                let edits: Vec<_> = fix.edits.iter().map(|e| json!({"range":self.range(e.span),"newText":e.insert})).collect();
                actions.push(json!({"title":fix.title,"kind":"quickfix","isPreferred":fix.applicability==Applicability::Safe,
                    "diagnostics":[self.diagnostic(uri,d)],"edit":{"changes":{(uri):edits}}}));
            }
        }
        Value::Array(actions)
    }

    fn is_call(&self, i: usize) -> bool {
        matches!(self.tokens.get(i + 1).map(|t| &t.tok), Some(Tok::Punct("("))) && (i == 0 || self.tokens[i - 1].tok != Tok::Punct("."))
    }

    fn symbol(&self, pos: &Value) -> Option<&Symbol> {
        let byte = self.offset(pos)?;
        let (i, t) = self.tokens.iter().enumerate().find(|(_, t)| t.span.start <= byte && byte < t.span.end)?;
        let name = match &t.tok {
            Tok::Ident(s) | Tok::UIdent(s) => s,
            _ => return None,
        };
        self.symbols.iter().find(|s| {
            s.name == *name
                && match s.kind {
                    12 => self.is_call(i),
                    5 | 23 => true,
                    _ => false,
                }
        })
    }

    fn request(&self, method: &str, uri: &str, p: &Value) -> Result<Value, (i32, &'static str)> {
        Ok(match method {
            "textDocument/codeAction" => self.actions(uri, p),
            "textDocument/documentSymbol" => Value::Array(
                self.symbols
                    .iter()
                    .map(|s| {
                        json!({"name":s.name,"kind":s.kind,
                "location":{"uri":uri,"range":self.range(s.span)}})
                    })
                    .collect(),
            ),
            "textDocument/formatting" => self.format(&p["options"]),
            "textDocument/hover" | "textDocument/definition" | "textDocument/rename" => {
                let Some(s) = self.symbol(&p["position"]) else { return Ok(Value::Null) };
                match method {
                    "textDocument/hover" => json!({"contents":{"kind":"plaintext","value":s.signature}}),
                    "textDocument/definition" => json!({"uri":uri,"range":self.range(s.span)}),
                    _ => {
                        let name = p["newName"].as_str().unwrap_or_default();
                        let valid = lex(name).is_ok_and(|ts| matches!(&ts[0].tok,Tok::Ident(id) if id==name));
                        if s.kind != 12 || !valid || self.symbols.iter().any(|other| other.name == name && other.span != s.span) {
                            return Err((-32602, "Expected a function and an unused function name"));
                        }
                        let references: Vec<_> = self
                            .tokens
                            .iter()
                            .enumerate()
                            .filter(|(i, t)| self.is_call(*i) && matches!(&t.tok,Tok::Ident(id) if *id==s.name))
                            .map(|(_, t)| t.span)
                            .collect();
                        // A builtin or a rule matching the new name can change how a call checks.
                        if self.errors.is_empty() {
                            let mut renamed = self.src.clone();
                            for span in references.iter().rev() {
                                renamed.replace_range(span.start..span.end, name);
                            }
                            if !tato::check_source(&renamed).1.is_empty() {
                                return Err((-32602, "Rename would introduce checker errors"));
                            }
                        }
                        let edits: Vec<_> = references.into_iter().map(|span| json!({"range":self.range(span),"newText":name})).collect();
                        json!({"changes":{(uri):edits}})
                    }
                }
            }
            _ => return Err((-32601, "Method not found")),
        })
    }

    fn format(&self, options: &Value) -> Value {
        if self.tokens.is_empty() {
            return json!([]);
        }
        let unit = if options["insertSpaces"] == false { "\t".into() } else { " ".repeat(options["tabSize"].as_u64().unwrap_or(2).min(16) as usize) };
        let mut tokens = self.tokens.iter().peekable();
        let mut depth = 0usize;
        let mut out = String::new();
        for (i, line) in self.src.split_inclusive('\n').enumerate() {
            let end = self.lines[i] + line.len();
            let indent = depth.saturating_sub(usize::from(line.trim_start().starts_with('}')));
            if !line.trim().is_empty() {
                out.push_str(&unit.repeat(indent));
                out.push_str(line.trim());
            }
            if line.ends_with("\r\n") {
                out.push('\r');
            }
            if line.ends_with('\n') {
                out.push('\n');
            }
            while tokens.peek().is_some_and(|t| t.span.start < end) {
                match tokens.next().unwrap().tok {
                    Tok::Punct("{") => depth += 1,
                    Tok::Punct("}") => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
        }
        if out == self.src {
            json!([])
        } else {
            json!([{"range":self.range(Span::new(0,self.src.len())),"newText":out}])
        }
    }
}
