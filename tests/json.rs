use tato::interp::{Interp, Value};
use tato::{call_tool, check_source, tools};

fn call(src: &str, name: &str, input: &str) -> Value {
    let (items, diags) = check_source(src);
    assert!(diags.is_empty(), "{diags:?}");
    Interp::new(src, &items.unwrap()).call_named(name, vec![Value::Text(input.into())]).unwrap()
}

const CODEC: &str = r#"
fn encode(t: Text) -> Result<Text, JsonError> { Ok(json.encode(json.parse(t)?)) }
fn pretty(t: Text) -> Result<Text, JsonError> { Ok(json.encode_pretty(json.parse(t)?)) }
fn parse(t: Text) -> Result<Json, JsonError> { json.parse(t) }
"#;

fn payload(v: Value, tag: &str) -> Value {
    match v {
        Value::Variant(n, mut xs) if n == tag => xs.remove(0),
        x => panic!("expected {tag}, got {x:?}"),
    }
}

fn field(v: &Value, name: &str) -> Value {
    match v {
        Value::Record(_, fs) => fs.iter().find(|(k, _)| k == name).unwrap().1.clone(),
        x => panic!("expected record, got {x:?}"),
    }
}

#[test]
fn corpus_round_trips_stably() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/json");
    let mut count = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|x| x != "json") {
            continue;
        }
        count += 1;
        let input = std::fs::read_to_string(&path).unwrap();
        let Value::Text(encoded) = payload(call(CODEC, "encode", &input), "Ok") else { panic!() };
        assert_eq!(payload(call(CODEC, "encode", &encoded), "Ok"), Value::Text(encoded.clone()), "{}", path.display());
        let Value::Text(pretty) = payload(call(CODEC, "pretty", &input), "Ok") else { panic!() };
        assert_eq!(payload(call(CODEC, "encode", &pretty), "Ok"), Value::Text(encoded));
    }
    assert!(count >= 5);
    assert_eq!(payload(call(CODEC, "encode", r#"{"z":0,"a":{"z":1,"a":2}}"#), "Ok"), Value::Text(r#"{"a":{"a":2,"z":1},"z":0}"#.into()));
}

#[test]
fn syntax_errors_have_positions() {
    for input in ["{\n\"x\":", r#""\q""#] {
        let err = payload(call(CODEC, "parse", input), "Err");
        assert!(matches!(field(&err, "line"), Value::Int(n) if n > 0));
        assert!(matches!(field(&err, "column"), Value::Int(n) if n > 0));
        assert_eq!(field(&err, "path"), Value::Text("$".into()));
    }
}

#[test]
fn decode_uses_the_tool_boundary_paths() {
    let src = r#"
    type Line = { qty: Int }
    type Envelope = { items: List<Line> }
    type Choice = Yes(Int) | No
    fn decode(t: Text) -> Result<Envelope, JsonError> { json.decode_Envelope(json.parse(t)?) }
    fn choice(t: Text) -> Result<Choice, JsonError> { json.decode_Choice(json.parse(t)?) }
    /// Count the supplied items.
    tool accept(items: List<Line>) -> Int { list.len(items) }
    "#;
    let input = r#"{"items":[{"qty":1},{"qty":"wrong"}]}"#;
    let err = payload(call(src, "decode", input), "Err");
    assert_eq!(field(&err, "path"), Value::Text("$.items[1].qty".into()));
    let items = check_source(src).0.unwrap();
    let tool = tools(&items).into_iter().find(|t| t.name == "accept").unwrap();
    let diag = call_tool(src, &items, tool, input).result.err().unwrap();
    assert_eq!(diag.code, "E0703");
    assert!(diag.message.contains("$.items[1].qty"));
    assert!(matches!(payload(call(src, "decode", r#"{"items":[{"qty":2}]}"#), "Ok"), Value::Record(_, _)));
    assert_eq!(payload(call(src, "choice", r#"{"Yes":3}"#), "Ok"), Value::Variant("Yes".into(), vec![Value::Int(3)]));
}

#[test]
fn json_values_are_typed_and_can_be_inspected() {
    let src = r#"
    fn inspect(t: Text) -> Result<Int, JsonError> {
        let j = json.parse(t)?;
        Ok(match j { JsonInt(n) => n, _ => 0 })
    }
    fn construct(t: Text) -> Text {
        json.encode(JsonObj([JsonEntry { key: t, value: JsonArr([JsonNull, JsonBool(true)]) }]))
    }
    "#;
    assert_eq!(payload(call(src, "inspect", "42"), "Ok"), Value::Int(42));
    assert_eq!(call(src, "construct", "x"), Value::Text(r#"{"x":[null,true]}"#.into()));
    for src in [
        "fn bad() -> Text { json.encode(1) }",
        "fn bad() -> Json { JsonStr(1) }",
        "fn bad(j: Json) -> Unit { json.decode_Missing(j) }",
        "fn decode_Envelope() -> Unit { () }",
    ] {
        assert!(!check_source(src).1.is_empty(), "{src}");
    }
}
