use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};
use tato::interp::{Interp, Value};

fn run(expr: &str, reply: &'static str) -> (String, String, Duration) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let src = format!("fn fetch(url: Text) -> Result<HttpResponse, HttpError> uses {{net}} {{ {expr} }}");
    let (items, diags) = tato::check_source(&src);
    assert!(diags.is_empty(), "{diags:?}");
    let url = format!("http://{}/test", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut reader = BufReader::new(&socket);
        let mut request = String::new();
        let mut len = 0;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            request.push_str(&line);
            if line == "\r\n" {
                break;
            }
            if let Some(size) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                len = size.trim().parse().unwrap();
            }
        }
        reader.take(len).read_to_string(&mut request).unwrap();
        if reply.is_empty() {
            thread::sleep(Duration::from_millis(800));
        } else {
            socket.write_all(reply.as_bytes()).unwrap();
        }
        request
    });
    let items = items.unwrap();
    let start = Instant::now();
    let result = Interp::new(&src, &items).call_named("fetch", vec![Value::Text(url)]).unwrap();
    let elapsed = start.elapsed();
    (result.to_string(), server.join().unwrap(), elapsed)
}

const REPLY: &str = "HTTP/1.1 404 Not Found\r\nX-Test: found\r\nContent-Length: 4\r\n\r\noops";
const CUSTOM: &str = r#"http.request(HttpRequest { method: "PUT", url: url, body: "hello",
    headers: [HttpHeader { name: "X-Test", value: "sent" }], timeout_ms: 1000, max_redirects: 0, max_bytes: 4 })"#;

#[test]
fn get_returns_even_error_responses() {
    let (result, request, _) = run("http.get(url)", REPLY);
    assert!(request.starts_with("GET /test "));
    assert!(result.starts_with("Ok(HttpResponse { status: 404"), "{result}");
    assert!(result.contains(r#"HttpHeader { name: "x-test", value: "found" }"#));
    assert!(result.contains(r#"body: "oops""#));
}

#[test]
fn methods_headers_and_limits() {
    let (result, request, _) = run(CUSTOM, REPLY);
    assert!(result.starts_with("Ok("), "{result}");
    assert!(request.starts_with("PUT /test ") && request.to_lowercase().contains("x-test: sent") && request.ends_with("hello"));
    assert!(run(&CUSTOM.replace("max_bytes: 4", "max_bytes: 3"), REPLY).0.contains("response exceeds max_bytes"));
    assert!(run(CUSTOM, "HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 0\r\n\r\n").0.contains("status: 302"));
}

#[test]
fn post_helpers() {
    let (_, request, _) = run(r#"http.post(url, "hello")"#, REPLY);
    assert!(request.starts_with("POST /test ") && request.ends_with("hello"));
    let (_, request, _) = run("http.post_json(url, [1, 2])", REPLY);
    assert!(request.starts_with("POST /test ") && request.to_lowercase().contains("content-type: application/json") && request.ends_with("[1,2]"));
}

#[test]
fn timeout_is_an_error() {
    let (result, _, elapsed) = run(&CUSTOM.replace("1000", "100"), "");
    assert!(result.starts_with("Err(") && result.contains("timeout"), "{result}");
    assert!(elapsed < Duration::from_millis(400), "{elapsed:?}");
}

#[test]
fn net_is_required_and_forbidden_transitively() {
    let src = r#"fn fetch() -> Result<HttpResponse, HttpError> { http.get("unused") }"#;
    assert_eq!(tato::check_source(src).1[0].code, "E0301");
    let src = r#"rule "pure": forbid effect net in "outer"
fn fetch() -> Result<HttpResponse, HttpError> uses {net} { http.get("unused") }
fn outer() -> Result<Int, HttpError> uses {net} { let r = fetch()?; Ok(r.status) }"#;
    let d = tato::check_source(src).1;
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].code, "E0601");
    assert!(d[0].message.contains("`fetch` -> `http.get`"));
}

#[test]
fn http_records_have_tool_schemas() {
    let src = "/// Send a request.\ntool send(req: HttpRequest) -> Result<HttpResponse, HttpError> uses {net} { http.request(req) }";
    let (items, diags) = tato::check_source(src);
    assert!(diags.is_empty(), "{diags:?}");
    let items = items.unwrap();
    let tato::ast::Item::Fn(f) = &items[0] else { panic!() };
    let schema = tato::schema::Types::new(&items).tool_descriptor(f);
    assert_eq!(schema["inputSchema"]["$defs"]["HttpRequest"]["properties"]["timeout_ms"]["type"], "integer");
    assert_eq!(schema["outputSchema"]["properties"]["status"]["type"], "integer");
    assert_eq!(schema["outputSchema"]["$defs"]["HttpHeader"]["properties"]["value"]["type"], "string");
}
