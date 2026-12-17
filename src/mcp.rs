//! File and compiler tools over the MCP stdio transport, JSON-RPC 2.0, one message per line.

mod compiler;
use crate::diag::render_human;
use crate::{ast, call_tool, tool_schemas, tools, ToolResult};
use serde_json::{json, Value as Json};
use std::io::{self, BufRead, Write};
use std::path::Path;

/// Newest first. 2026-07-28 dropped the `initialize` handshake, so it is not one of these.
const PROTOCOLS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Answers requests from `input` on `output` until `input` ends. What tools print goes to `log`.
/// Assumes the program checked clean.
pub fn serve(file: &str, src: &str, items: &[ast::Item], input: impl BufRead, output: impl Write, log: impl Write) -> io::Result<()> {
    transport(Server::File(file, src, items), input, output, log)
}

pub fn compiler(root: &Path, input: impl BufRead, output: impl Write) -> io::Result<()> {
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "expected a workspace directory"));
    }
    transport(Server::Compiler(&root), input, output, io::sink())
}

#[derive(Clone, Copy)]
enum Server<'a> {
    File(&'a str, &'a str, &'a [ast::Item]),
    Compiler(&'a Path),
}

fn transport(server: Server<'_>, mut input: impl BufRead, mut output: impl Write, mut log: impl Write) -> io::Result<()> {
    let mut line = vec![];
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        if let Some(reply) = handle(server, &line, &mut log)? {
            writeln!(output, "{}", reply)?;
            output.flush()?;
        }
    }
}

fn handle(server: Server<'_>, line: &[u8], log: &mut impl Write) -> io::Result<Option<Json>> {
    let msg: Json = match serde_json::from_slice(line) {
        Ok(m) => m,
        Err(e) => return Ok(Some(error(Json::Null, -32700, format!("parse error: {}", e)))),
    };
    let Some(method) = msg.get("method").and_then(Json::as_str) else {
        // We send no requests, so a response from the client has nothing to answer.
        if msg.get("result").is_some() || msg.get("error").is_some() {
            return Ok(None);
        }
        return Ok(Some(error(Json::Null, -32600, "invalid request: expected an object with a `method`".into())));
    };
    let Some(id) = msg.get("id").cloned() else { return Ok(None) };
    let params = msg.get("params").unwrap_or(&Json::Null);
    let result = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str();
            let version = PROTOCOLS.into_iter().find(|v| Some(*v) == asked).unwrap_or(PROTOCOLS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "tato", "version": env!("CARGO_PKG_VERSION")},
            })
        }
        "ping" => json!({}),
        "tools/list" => match server {
            Server::File(_, _, items) => tool_schemas(items),
            Server::Compiler(_) => compiler::schemas(),
        },
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return Ok(Some(error(id, -32602, "`params.name` must be the name of a tool".into())));
            };
            match server {
                Server::Compiler(root) => {
                    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                    match compiler::call(root, name, args) {
                        None => return Ok(Some(error(id, -32602, format!("unknown tool `{}`", name)))),
                        Some(Ok(v)) => json!({"content":[text(v.to_string())],"structuredContent":v,"isError":false}),
                        Some(Err(e)) => json!({"content":[text(e)],"isError":true}),
                    }
                }
                Server::File(file, src, items) => {
                    let Some(tool) = tools(items).find(|f| f.name == name) else {
                        return Ok(Some(error(id, -32602, format!("unknown tool `{}`", name))));
                    };
                    let args = params.get("arguments").map_or_else(|| "{}".to_string(), Json::to_string);
                    let call = call_tool(src, items, tool, &args);
                    for printed in &call.output {
                        writeln!(log, "{}", printed)?;
                    }
                    match call.result {
                        Ok(ToolResult::Ok(v)) => {
                            let mut r = json!({"content": [text(v.to_string())], "isError": false});
                            // Before 2026-07-28 `structuredContent` can only be an object.
                            if v.is_object() {
                                r["structuredContent"] = v;
                            }
                            r
                        }
                        Ok(ToolResult::Err(e)) => json!({"content": [text(e.to_string())], "isError": true}),
                        Err(d) => json!({"content": [text(render_human(&d, file, src))], "isError": true}),
                    }
                }
            }
        }
        _ => return Ok(Some(error(id, -32601, format!("method not found: `{}`", method)))),
    };
    Ok(Some(json!({"jsonrpc": "2.0", "id": id, "result": result})))
}

fn text(s: String) -> Json {
    json!({"type": "text", "text": s})
}

fn error(id: Json, code: i64, message: String) -> Json {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}
