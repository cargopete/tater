//! Blocking HTTP host bindings. Share the record declarations with tool schemas.
use crate::{ast::Item, interp::Value};
use std::{sync::LazyLock, time::Duration};
use ureq::http::Request;

pub(crate) fn types() -> &'static [Item] {
    static TYPES: LazyLock<Vec<Item>> = LazyLock::new(|| {
        crate::parser::parse(
            "
type HttpHeader = { name: Text, value: Text }
type HttpRequest = { method: Text, url: Text, headers: List<HttpHeader>, body: Text, timeout_ms: Int, max_redirects: Int, max_bytes: Int }
type HttpResponse = { status: Int, headers: List<HttpHeader>, body: Text }
type HttpError = { message: Text }
",
        )
        .expect("valid HTTP record definitions")
    });
    &TYPES
}

pub(crate) fn call(member: &str, args: &[Value]) -> Value {
    match send(member, args) {
        Ok(response) => Value::Variant("Ok".into(), vec![response]),
        Err(message) => Value::Variant("Err".into(), vec![Value::Record("HttpError".into(), vec![("message".into(), Value::Text(message.into()))])]),
    }
}

fn field<'a>(record: &'a Value, name: &str) -> &'a Value {
    let Value::Record(_, fields) = record else { unreachable!() };
    &fields.iter().find(|(key, _)| key == name).expect("checked HTTP field").1
}

fn text(value: &Value) -> &str {
    let Value::Text(s) = value else { unreachable!() };
    s
}

fn number(record: &Value, name: &str) -> i64 {
    let Value::Int(n) = field(record, name) else { unreachable!() };
    *n
}

// Keep URLs and header values out of errors.
fn error(err: ureq::Error) -> &'static str {
    match err {
        ureq::Error::Timeout(_) => "HTTP timeout",
        ureq::Error::BodyExceedsLimit(_) => "response exceeds max_bytes",
        ureq::Error::TooManyRedirects => "too many redirects",
        _ => "HTTP transport error",
    }
}

fn send(member: &str, args: &[Value]) -> Result<Value, &'static str> {
    let mut builder = Request::builder();
    let (mut timeout, mut redirects, mut limit) = (10_000, 5, 1_048_576);
    let first = &args[0];
    let json;
    let (method, url, body) = match member {
        "get" => ("GET", text(first), ""),
        "post" => ("POST", text(first), text(&args[1])),
        "post_json" => {
            builder = builder.header("Content-Type", "application/json");
            json = crate::schema::encode(&args[1]).to_string();
            ("POST", text(first), json.as_str())
        }
        "request" => {
            timeout = number(first, "timeout_ms");
            redirects = number(first, "max_redirects");
            limit = number(first, "max_bytes");
            let Value::List(headers) = field(first, "headers") else { unreachable!() };
            for h in headers {
                let name = text(field(h, "name"));
                if ["content-length", "transfer-encoding", "host"].iter().any(|k| name.eq_ignore_ascii_case(k)) {
                    return Err("reserved HTTP header");
                }
                builder = builder.header(name, text(field(h, "value")));
            }
            (text(field(first, "method")), text(field(first, "url")), text(field(first, "body")))
        }
        _ => unreachable!(),
    };
    if timeout <= 0 || limit < 0 {
        return Err("expected positive timeout_ms and nonnegative max_bytes");
    }
    let redirects = u32::try_from(redirects).map_err(|_| "invalid max_redirects")?;
    let request = builder.method(method).uri(url).body(body).map_err(|_| "invalid HTTP request")?;
    if !matches!(request.uri().scheme_str(), Some("http" | "https")) || request.uri().host().is_none() {
        return Err("expected an absolute HTTP or HTTPS URL");
    }
    let agent = ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_millis(timeout as u64)))
        .max_redirects(redirects)
        .max_redirects_will_error(redirects > 0)
        .build()
        .new_agent();
    let mut response = agent.run(request).map_err(error)?;
    let mut headers = Vec::new();
    for (name, value) in response.headers() {
        let value = std::str::from_utf8(value.as_bytes()).map_err(|_| "invalid UTF-8 header")?;
        headers.push(Value::Record("HttpHeader".into(), vec![("name".into(), Value::Text(name.to_string())), ("value".into(), Value::Text(value.into()))]));
    }
    let bytes = response.body_mut().with_config().limit(limit as u64 + 1).read_to_vec().map_err(error)?;
    if bytes.len() as u64 > limit as u64 {
        return Err("response exceeds max_bytes");
    }
    let body = String::from_utf8(bytes).map_err(|_| "invalid UTF-8 body")?;
    Ok(Value::Record(
        "HttpResponse".into(),
        vec![("status".into(), Value::Int(response.status().as_u16().into())), ("headers".into(), Value::List(headers)), ("body".into(), Value::Text(body))],
    ))
}
