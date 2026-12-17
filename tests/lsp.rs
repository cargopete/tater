use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdout, Command, Stdio};

const TATO: &str = env!("CARGO_BIN_EXE_tato");
const URI: &str = "file:///buffer.tato";

struct Client {
    child: Child,
    out: BufReader<ChildStdout>,
}

impl Client {
    fn start() -> Self {
        let mut child = Command::new(TATO).arg("lsp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut client = Self { child, out };
        assert_eq!(client.request("initialize", json!({}))["capabilities"]["textDocumentSync"], 1);
        client.send(json!({"method":"initialized","params":{}}));
        client
    }

    fn send(&mut self, mut msg: Value) {
        msg["jsonrpc"] = json!("2.0");
        let body = msg.to_string();
        write!(self.child.stdin.as_mut().unwrap(), "Content-Length: {}\r\n\r\n{}", body.len(), body).unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut header = String::new();
        self.out.read_line(&mut header).unwrap();
        let length = header.trim().strip_prefix("Content-Length: ").unwrap().parse().unwrap();
        header.clear();
        self.out.read_line(&mut header).unwrap();
        assert_eq!(header, "\r\n");
        let mut body = vec![0; length];
        self.out.read_exact(&mut body).unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.send(json!({"method":method,"id":"a","params":params}));
        let msg = self.receive();
        assert_eq!(msg["id"], "a");
        assert!(msg.get("error").is_none(), "{msg}");
        msg["result"].clone()
    }

    fn open(&mut self, src: &str) -> Value {
        self.send(json!({"method":"textDocument/didOpen","params":{"textDocument":{"uri":URI,"version":1,"languageId":"tato","text":src}}}));
        let msg = self.receive();
        assert_eq!(msg["method"], "textDocument/publishDiagnostics");
        msg["params"]["diagnostics"].clone()
    }

    fn stop(mut self) {
        assert!(self.request("shutdown", Value::Null).is_null());
        self.send(json!({"method":"exit"}));
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn checker_and_editor_agree_and_a_grouped_fix_clears_the_errors() {
    let mut client = Client::start();
    for file in ["syntax_error", "names", "effect_chain"] {
        let path = format!("tests/golden/{file}.tato");
        let mut src = std::fs::read_to_string(&path).unwrap();
        let check = Command::new(TATO).args(["check", &path, "--json"]).output().unwrap();
        assert_eq!(check.status.code(), Some(1));
        let codes: Vec<_> = String::from_utf8(check.stdout)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter_map(|d| d.get("code").cloned())
            .collect();
        assert!(!codes.is_empty());
        let errors = client.open(&src);
        assert_eq!(errors.as_array().unwrap().iter().map(|d| d["code"].clone()).collect::<Vec<_>>(), codes);
        if file != "effect_chain" {
            client.send(json!({"method":"textDocument/didClose","params":{"textDocument":{"uri":URI}}}));
            assert_eq!(client.receive()["params"]["diagnostics"], json!([]));
            continue;
        }
        let actions =
            client.request("textDocument/codeAction", json!({"textDocument":{"uri":URI},"range":errors[0]["range"],"context":{"diagnostics":errors}}));
        let edits = actions[0]["edit"]["changes"][URI].as_array().unwrap();
        assert_eq!(edits.len(), 2);
        for edit in edits.iter().rev() {
            let start = &edit["range"]["start"];
            assert_eq!(start, &edit["range"]["end"]);
            // This fixture is ASCII and both edits are insertions.
            let offset = src.split_inclusive('\n').take(start["line"].as_u64().unwrap() as usize).map(str::len).sum::<usize>()
                + start["character"].as_u64().unwrap() as usize;
            src.insert_str(offset, edit["newText"].as_str().unwrap());
        }
        client.send(json!({"method":"textDocument/didChange","params":{"textDocument":{"uri":URI,"version":2},"contentChanges":[{"text":src}]}}));
        let msg = client.receive();
        assert_eq!(msg["params"]["version"], 2);
        assert_eq!(msg["params"]["diagnostics"], json!([]));
    }
    client.stop();
}

#[test]
fn navigation_rename_and_format_use_the_open_buffer() {
    let mut client = Client::start();
    let src = "fn show(n: Int) -> Unit uses {io} {\nio.print(n)  \n}\nfn main() -> Unit uses {io} { io.print(\"🦀 show()\"); show(3) }\n";
    assert_eq!(client.open(src), json!([]));
    let col = src.lines().nth(3).unwrap().split("show(3)").next().unwrap().encode_utf16().count();
    let mut params = json!({"textDocument":{"uri":URI},"position":{"line":3,"character":col}});
    let hover = client.request("textDocument/hover", params.clone());
    assert_eq!(hover["contents"]["value"], "fn show(n: Int) -> Unit uses {io}");
    let def = client.request("textDocument/definition", params.clone());
    assert_eq!(def["range"]["start"], json!({"line":0,"character":3}));
    let symbols = client.request("textDocument/documentSymbol", params.clone());
    assert_eq!(symbols[1]["name"], "main");
    params["newName"] = json!("display");
    let edit = client.request("textDocument/rename", params.clone());
    assert_eq!(edit["changes"][URI].as_array().unwrap().len(), 2);
    assert_eq!(edit["changes"][URI][1]["range"]["start"], params["position"]);
    params["options"] = json!({"insertSpaces":true,"tabSize":2});
    let format = client.request("textDocument/formatting", params);
    assert_eq!(format[0]["newText"], src.replace("io.print(n)  ", "  io.print(n)"));
    client.stop();
}
