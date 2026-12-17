//! Import closed JSON schemas as typed stdio MCP bindings.
use crate::{ast::FnDecl, interp::Value, schema};
use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};

struct Client {
    child: Child,
    input: ChildStdin,
    output: std::sync::mpsc::Receiver<Result<String, String>>,
    id: u64,
}
impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Client {
    fn start(command: &str) -> Result<Self, String> {
        let mut child = Command::new("sh")
            .args(["-c", command])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| e.to_string())?;
        let input = child.stdin.take().unwrap();
        let reader = BufReader::new(child.stdout.take().unwrap());
        let (sender, output) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            for line in reader.lines() {
                if sender.send(line.map_err(|e| e.to_string())).is_err() {
                    break;
                }
            }
        });
        let mut c = Self { child, input, output, id: 0 };
        let initialized = c.request("initialize", json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"tato","version":"0.1.0"}}))?;
        if !["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"].contains(&initialized["protocolVersion"].as_str().unwrap_or("")) {
            return Err("unsupported MCP protocol version".into());
        }
        writeln!(c.input, "{}", json!({"jsonrpc":"2.0","method":"notifications/initialized"})).map_err(|e| e.to_string())?;
        c.input.flush().map_err(|e| e.to_string())?;
        Ok(c)
    }
    fn request(&mut self, method: &str, params: Json) -> Result<Json, String> {
        self.id += 1;
        writeln!(self.input, "{}", json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params})).map_err(|e| e.to_string())?;
        self.input.flush().map_err(|e| e.to_string())?;
        loop {
            let line = self.output.recv_timeout(std::time::Duration::from_secs(30)).map_err(|e| format!("MCP response unavailable: {e}"))??;
            let msg: Json = serde_json::from_str(&line).map_err(|e| e.to_string())?;
            if msg["jsonrpc"] != "2.0" {
                return Err("invalid JSON-RPC version".into());
            }
            if msg.get("id").is_some() && msg.get("method").is_some() {
                writeln!(self.input, "{}", json!({"jsonrpc":"2.0","id":msg["id"],"error":{"code":-32601,"message":"client method not supported"}}))
                    .map_err(|e| e.to_string())?;
                self.input.flush().map_err(|e| e.to_string())?;
                continue;
            }
            if msg.get("id").is_none() {
                continue;
            }
            if msg["id"] != self.id {
                return Err("unexpected MCP response id".into());
            }
            if let Some(e) = msg.get("error") {
                return Err(e.to_string());
            }
            return msg.get("result").cloned().ok_or_else(|| "missing MCP result".into());
        }
    }
}
fn ident(s: &str) -> bool {
    !s.is_empty() && s.bytes().enumerate().all(|(i, c)| c.is_ascii_alphabetic() || c == b'_' || i > 0 && c.is_ascii_digit())
}
fn ty(s: &Json, name: &str, defs: &mut String) -> Result<String, String> {
    let obj = s.as_object().ok_or("expected schema object")?;
    for key in obj.keys() {
        if !["type", "description", "title"].contains(&key.as_str())
            && !(s["type"] == "object" && ["properties", "required", "additionalProperties"].contains(&key.as_str()))
            && !(s["type"] == "array" && key == "items")
        {
            return Err(format!("{name}: unsupported schema keyword {key}"));
        }
    }
    Ok(match s["type"].as_str() {
        Some("integer") => "Int".into(),
        Some("string") => "Text".into(),
        Some("boolean") => "Bool".into(),
        Some("null") => "Unit".into(),
        Some("array") => format!("List<{}>", ty(&s["items"], &format!("{name}Item"), defs)?),
        Some("object") => {
            if s["additionalProperties"] != false {
                return Err(format!("{name}: open objects cannot be represented"));
            }
            let props = s["properties"].as_object().ok_or("missing properties")?;
            let required = s.get("required").cloned().unwrap_or(json!([]));
            let required = required.as_array().ok_or("required must be an array")?;
            if required.iter().any(|r| r.as_str().is_none_or(|r| !props.contains_key(r))) {
                return Err("invalid required property".into());
            }
            let mut fields = vec![];
            for (i, (field, v)) in props.iter().enumerate() {
                if !ident(field) {
                    return Err(format!("unrepresentable field {field}"));
                }
                let t = ty(v, &format!("{name}Field{i}"), defs)?;
                if !required.contains(&json!(field)) {
                    return Err(format!("{name}.{field}: optional non-nullable fields cannot be represented"));
                }
                fields.push(format!("{field}: {t}"));
            }
            defs.push_str(&format!("type {name} = {{ {} }}\n", fields.join(", ")));
            name.into()
        }
        _ => return Err(format!("{name}: unsupported schema type")),
    })
}
/// Discover all tools and produce source. Unsupported schemas abort the entire import.
pub fn import(module: &str, command: &str) -> Result<String, String> {
    if !ident(module) {
        return Err("invalid module name".into());
    }
    let mut client = Client::start(command)?;
    let mut source = String::new();
    let mut cursor = Json::Null;
    let mut names = std::collections::BTreeSet::new();
    let mut cursors = std::collections::BTreeSet::new();
    loop {
        let page = client.request("tools/list", if cursor.is_null() { json!({}) } else { json!({"cursor":cursor}) })?;
        for tool in page["tools"].as_array().ok_or("missing tools array")? {
            let name = tool["name"].as_str().ok_or("missing tool name")?;
            if !ident(name) || !names.insert(name.to_string()) {
                return Err(format!("invalid or duplicate tool name {name}"));
            }
            let base = format!(
                "Mcp{}Tool{}",
                module.bytes().map(|b| format!("{b:02x}")).collect::<String>(),
                name.bytes().map(|b| format!("{b:02x}")).collect::<String>()
            );
            let input = ty(&tool["inputSchema"], &format!("{base}Input"), &mut source)?;
            let output = ty(&tool["outputSchema"], &format!("{base}Output"), &mut source)?;
            source.push_str(&format!(
                "/// Imported MCP tool.\nextern tool {module}_{name}(args: {input}) -> Result<{output}, Text> uses {{mcp_{module}}} = {} {}\n",
                json!(command),
                json!(name)
            ));
        }
        let next = page.get("nextCursor").cloned().unwrap_or(Json::Null);
        if next.is_null() {
            break;
        }
        if !next.is_string() || !cursors.insert(next.to_string()) {
            return Err("invalid pagination cursor".into());
        }
        cursor = next;
    }
    let (_, diagnostics) = crate::check_source(&source);
    if !diagnostics.is_empty() {
        return Err(format!("generated bindings are not representable: {diagnostics:?}"));
    }
    Ok(source)
}
pub(crate) fn call(command: &str, remote: &str, f: &FnDecl, args: &[Value], src: &str) -> Value {
    let result = (|| {
        let mut c = Client::start(command)?;
        let r = c.request("tools/call", json!({"name":remote,"arguments":schema::encode(&args[0])}))?;
        if r["isError"] == true {
            return Err(r["content"].to_string());
        }
        let value = match r.get("structuredContent") {
            Some(v) => v.clone(),
            None => serde_json::from_str(r["content"][0]["text"].as_str().ok_or("missing result content")?).map_err(|e| e.to_string())?,
        };
        let items = crate::parser::parse(src).map_err(|_| "invalid source")?;
        schema::Types::new(&items).decode(&f.ret.args[0], &value, "$")
    })();
    match result {
        Ok(v) => Value::Variant("Ok".into(), vec![v]),
        Err(e) => Value::Variant("Err".into(), vec![Value::Text(e)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_unrepresentable_schemas() {
        for schema in [
            json!({"type":"number"}),
            json!({"type":"string","enum":["a"]}),
            json!({"type":"object","properties":{}}),
            json!({"type":"integer","minimum":0}),
            json!({"$ref":"#/$defs/A"}),
        ] {
            assert!(ty(&schema, "Test", &mut String::new()).is_err(), "{schema}");
        }
    }
}
