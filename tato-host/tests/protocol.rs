use serde_json::{json, Value};
use tato_host::{args, Host};

args! { struct Divide { numerator: i64, denominator: i64 } }

#[test]
fn errors_preserve_ids_and_the_next_call_still_works() {
    let mut host = Host::default();
    host.register("divide", "Divide integers.", "math", |a: Divide| a.numerator.checked_div(a.denominator).ok_or("invalid division"));
    assert_eq!(host.declarations(), "/// Divide integers.\nextern fn divide(numerator: Int, denominator: Int) -> Int uses {math}\n");
    let requests = br#"broken
{"id":2,"fn":"missing","args":{}}
{"id":3,"fn":"divide","args":{"numerator":"six","denominator":2}}
{"id":4,"fn":"divide","args":{"numerator":6,"denominator":0}}
{"id":5,"fn":"divide","args":{"denominator":2,"numerator":6}}
"#;
    let mut replies = Vec::new();
    host.serve_io(&requests[..], &mut replies).unwrap();
    let lines = String::from_utf8(replies).unwrap();
    let values: Vec<Value> = lines.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(values.len(), 5);
    assert!(values[0]["id"].is_null() && values[0]["err"].is_string());
    assert_eq!(values[1], json!({"id":2,"err":"unknown extern missing"}));
    assert_eq!(values[2]["id"], 3);
    assert!(values[2]["err"].is_string());
    assert_eq!(values[3], json!({"id":4,"err":"invalid division"}));
    assert_eq!(values[4], json!({"id":5,"ok":3}));
}

args! { struct Empty {} }

#[derive(serde::Serialize)]
struct Record {
    text: String,
}

impl tato_host::TatoType for Record {
    const NAME: &'static str = "Record";
}

#[test]
fn records_are_encoded_on_one_line() {
    let mut host = Host::default();
    host.register("read", "Read text.", "store", |_: Empty| Ok::<_, String>(Record { text: "two\nlines".into() }));
    assert_eq!(host.declarations(), "/// Read text.\nextern fn read() -> Record uses {store}\n");
    let mut output = Vec::new();
    host.serve_io(&br#"{"id":7,"fn":"read","args":{}}"#[..], &mut output).unwrap();
    assert_eq!(output.iter().filter(|&&b| b == b'\n').count(), 1);
    assert_eq!(serde_json::from_slice::<Value>(&output).unwrap(), json!({"id":7,"ok":{"text":"two\nlines"}}));
}

#[test]
fn malformed_requests_do_not_invoke_the_handler() {
    let mut host = Host::default();
    host.register("act", "Act.", "store", |_: Empty| -> Result<(), String> { panic!("unexpected call") });
    let requests = br#"{"fn":"act","args":{}}
{"id":1,"fn":"act","args":[]}
"#;
    let mut output = Vec::new();
    host.serve_io(&requests[..], &mut output).unwrap();
    let replies: Vec<Value> = serde_json::Deserializer::from_slice(&output).into_iter().collect::<Result<_, _>>().unwrap();
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0]["id"], Value::Null);
    assert_eq!(replies[1]["id"], 1);
    assert!(replies.iter().all(|reply| reply["err"].is_string()));
}
