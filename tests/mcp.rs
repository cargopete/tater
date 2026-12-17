//! `tato mcp serve`, end to end: the real binary, spoken to over pipes.

use serde_json::{json, Value as Json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

const ORDERS: &str = "examples/tools/orders.tato";

fn tato(args: &[&str]) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_tato"));
    c.args(args).current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    c
}

struct Server {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    next_id: i64,
}

impl Server {
    fn start() -> Server {
        Self::with_args(&["mcp", "serve", ORDERS])
    }

    fn with_args(args: &[&str]) -> Server {
        let mut child = tato(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        // Read on a thread, so a server that never answers fails the test instead of hanging it.
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in out.lines() {
                if tx.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Server { stdin: child.stdin.take(), child, lines, next_id: 0 }
    }

    fn send(&mut self, line: &[u8]) {
        let w = self.stdin.as_mut().unwrap();
        w.write_all(line).unwrap();
        w.write_all(b"\n").unwrap();
    }

    fn recv(&self) -> Json {
        let line = self.lines.recv_timeout(Duration::from_secs(20)).expect("no response from the server");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("stdout line is not JSON ({}): {}", e, line))
    }

    fn request(&mut self, method: &str, params: Json) -> Json {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string().as_bytes());
        let r = self.recv();
        assert_eq!(r["jsonrpc"], "2.0", "{}", r);
        assert_eq!(r["id"], id, "{}", r);
        r
    }

    fn call(&mut self, tool: &str, arguments: Json) -> Json {
        let r = self.request("tools/call", json!({"name": tool, "arguments": arguments}));
        assert!(r.get("error").is_none(), "{}", r);
        r["result"].clone()
    }

    /// Closes stdin, waits for a clean exit, and returns what is left of stdout and all of stderr.
    fn finish(mut self) -> (Vec<String>, String) {
        drop(self.stdin.take());
        let rest: Vec<String> = self.lines.iter().collect();
        let mut err = String::new();
        self.child.stderr.take().unwrap().read_to_string(&mut err).unwrap();
        assert!(self.child.wait().unwrap().success(), "{}", err);
        (rest, err)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn text(result: &Json) -> &str {
    assert_eq!(result["content"][0]["type"], "text", "{}", result);
    result["content"][0]["text"].as_str().unwrap()
}

#[test]
fn a_client_can_initialize_list_and_call() {
    let mut s = Server::start();
    let init = s.request("initialize", json!({"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}));
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert_eq!(init["result"]["serverInfo"]["name"], "tato");
    s.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string().as_bytes());

    let list = s.request("tools/list", json!({}));
    let schema: Json = serde_json::from_slice(&tato(&["schema", ORDERS]).output().unwrap().stdout).unwrap();
    assert_eq!(list["result"]["tools"], schema["tools"]);
    assert_eq!(list["result"]["tools"][0]["name"], "lookup_order");
    assert_eq!(list["result"]["tools"][0]["inputSchema"]["properties"]["id"], json!({"type": "integer"}));

    let result = s.call("lookup_order", json!({"id": 1001}));
    let cli: Json = serde_json::from_slice(&tato(&["call", ORDERS, "lookup_order", r#"{"id": 1001}"#]).output().unwrap().stdout).unwrap();
    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"], cli);
    assert_eq!(serde_json::from_str::<Json>(text(&result)).unwrap(), cli);

    let (rest, _) = s.finish();
    assert!(rest.is_empty(), "{:?}", rest);
}

#[test]
fn version_negotiation() {
    let mut s = Server::start();
    for (asked, got) in [("2024-11-05", "2024-11-05"), ("2025-06-18", "2025-06-18"), ("1999-01-01", "2025-11-25")] {
        assert_eq!(s.request("initialize", json!({"protocolVersion": asked}))["result"]["protocolVersion"], got);
    }
}

#[test]
fn bad_arguments_and_failed_contracts_are_tool_errors() {
    let mut s = Server::start();
    let r = s.call("lookup_order", json!({"id": "1001"}));
    assert_eq!(r["isError"], true);
    assert!(text(&r).contains("E0703") && text(&r).contains("$.id"), "{}", r);

    let r = s.call("lookup_order", json!([1001]));
    assert_eq!(r["isError"], true);
    assert!(text(&r).contains("E0703"), "{}", r);

    let r = s.call("lookup_order", json!({"id": -1}));
    assert_eq!(r["isError"], true);
    assert!(text(&r).contains("E0403"), "{}", r);

    let r = s.call("lookup_order", json!({"id": 7}));
    assert_eq!(r["isError"], true);
    assert_eq!(text(&r), r#""no order 7""#);
    assert!(r.get("structuredContent").is_none(), "an Err does not match the outputSchema");

    assert_eq!(s.call("lookup_order", json!({"id": 1001}))["isError"], false);
}

#[test]
fn effect_output_goes_to_stderr() {
    let mut s = Server::start();
    let r = s.call("add_note", json!({"order_id": 1001, "note": "rang back"}));
    assert_eq!(r, json!({"content": [{"type": "text", "text": "null"}], "isError": false}));
    let (rest, err) = s.finish();
    assert!(rest.is_empty(), "more than the one response on stdout: {:?}", rest);
    assert!(err.contains("[net.post stub] would POST \"rang back\""), "{}", err);
}

#[test]
fn protocol_errors_do_not_stop_the_server() {
    let mut s = Server::start();
    assert_eq!(s.request("resources/nope", json!({}))["error"]["code"], -32601);
    assert_eq!(s.request("tools/call", json!({"name": "drop_tables"}))["error"]["code"], -32602);
    assert_eq!(s.request("tools/call", json!({}))["error"]["code"], -32602);

    for (line, code) in [(&b"{not json"[..], -32700), (b"\xff\xfe", -32700), (b"[]", -32600), (b"42", -32600), (br#"{"id": 9}"#, -32600)] {
        s.send(line);
        let r = s.recv();
        assert_eq!(r["error"]["code"], code, "{}", r);
    }

    // Notifications, client responses and blank lines get no answer: the next line out is the ping's.
    s.send(br#"{"jsonrpc": "2.0", "method": "notifications/cancelled"}"#);
    s.send(br#"{"jsonrpc": "2.0", "id": 5, "result": {}}"#);
    s.send(b"");
    assert_eq!(s.request("ping", json!({}))["result"], json!({}));
}

#[test]
fn a_file_with_diagnostics_is_not_served() {
    let out = tato(&["mcp", "serve", "tests/golden/tool_errors.tato"]).stdin(Stdio::null()).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("error[E07"));
}

#[test]
fn usage_errors() {
    for args in [&["mcp", "serve"][..], &["mcp", "bogus", ORDERS], &["mcp", "serve", ORDERS, "extra"], &["mcp", "serve", "no/such.tato"]] {
        let out = tato(args).stdin(Stdio::null()).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{:?}", args);
        assert!(out.stdout.is_empty(), "{:?}", args);
    }
}

#[test]
fn compiler_lists_tools_and_matches_check_json() {
    let mut server = Server::with_args(&["mcp", "compiler"]);
    let list = server.request("tools/list", json!({}));
    let names: Vec<_> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["check", "fix", "view", "test", "explain", "query", "ast"]);
    for tool in list["result"]["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        let args = if name == "explain" { json!({"code":"E0301"}) } else { json!({"path":ORDERS}) };
        assert!(jsonschema::validator_for(&tool["inputSchema"]).unwrap().is_valid(&args));
        let reply = server.call(name, args);
        assert!(jsonschema::validator_for(&tool["outputSchema"]).unwrap().is_valid(&reply["structuredContent"]), "{name}: {reply}");
    }
    let path = "examples/raft/broken_demo.tato";
    let out = tato(&["check", path, "--json"]).output().unwrap();
    let mut lines: Vec<Json> = String::from_utf8(out.stdout).unwrap().lines().map(|s| serde_json::from_str(s).unwrap()).collect();
    let summary = lines.pop().unwrap();
    assert!(!lines.is_empty());
    let reply = server.call("check", json!({"path":path}));
    assert_eq!(reply["structuredContent"], json!({"diagnostics":lines,"summary":summary["summary"]}));
    assert_eq!(serde_json::from_str::<Json>(text(&reply)).unwrap(), reply["structuredContent"]);
    let args = json!({"path":ORDERS});
    assert_eq!(server.call("test", args.clone())["structuredContent"]["summary"]["passed"], 2);
    assert!(server.call("view", args.clone())["structuredContent"]["view"].as_str().unwrap().contains("Shipment"));
    assert_eq!(server.call("ast", args)["structuredContent"]["items"][0]["Machine"]["name"], "Shipment");
    let matches = server.call("query", json!({"path":ORDERS,"name":"Order"}));
    assert_eq!(matches["structuredContent"]["matches"][0]["kind"], "type");
    assert!(server.call("explain", json!({"code":"E0301"}))["structuredContent"]["explanation"].is_string());
    server.finish();
}

#[test]
fn compiler_plans_before_writing_and_refuses_escapes() {
    use std::fs;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("target/mcp-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let path = root.join("demo.tato");
    let src = "test \"same\" { assert(true) }\ntest \"same\" { assert(true) }\nfn trace() -> Unit { io.print(\"hello\") }\nfn wrong() -> Int { true }\n";
    fs::write(&path, src).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let mut server = Server::with_args(&["mcp", "compiler", root.to_str().unwrap()]);
    let plan = server.call("fix", json!({"path":"demo.tato"}));
    assert_eq!(plan["structuredContent"]["written"], false);
    assert_eq!(plan["structuredContent"]["fixes"].as_array().unwrap().len(), 1);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    assert_eq!(fs::read_to_string(&path).unwrap(), src);
    for args in [json!({"path":"demo.tato","apply":"true"}), json!({"path":"../../examples/tools/orders.tato","apply":true})] {
        assert_eq!(server.call("fix", args)["isError"], true);
    }
    let outside = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(ORDERS);
    assert_eq!(server.call("check", json!({"path":outside}))["isError"], true);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside, root.join("link.tato")).unwrap();
        assert_eq!(server.call("check", json!({"path":"link.tato"}))["isError"], true);
    }
    let applied = server.call("fix", json!({"path":"demo.tato","apply":true}));
    assert_eq!(applied["structuredContent"]["written"], true);
    assert_eq!(fs::read_to_string(path).unwrap(), src.replace("\ntest \"same\"", "\ntest \"same 2\""));
    server.finish();
    fs::remove_dir_all(root).unwrap();
}
