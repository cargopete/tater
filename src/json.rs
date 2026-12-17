//! JSON text and the shared tool-boundary decoder.
use crate::ast::{Item, TypeExpr};
use crate::diag::Span;
use crate::interp::Value;

fn result(value: Result<Value, Value>) -> Value {
    match value {
        Ok(v) => Value::Variant("Ok".into(), vec![v]),
        Err(v) => Value::Variant("Err".into(), vec![v]),
    }
}

fn error(message: String, line: usize, column: usize, path: String) -> Value {
    Value::Record(
        "JsonError".into(),
        vec![
            ("column".into(), Value::Int(column as i64)),
            ("line".into(), Value::Int(line as i64)),
            ("message".into(), Value::Text(message)),
            ("path".into(), Value::Text(path)),
        ],
    )
}

fn from_json(j: serde_json::Value) -> Value {
    use serde_json::Value as J;
    let (tag, args) = match j {
        J::Null => ("JsonNull", vec![]),
        J::Bool(v) => ("JsonBool", vec![Value::Bool(v)]),
        J::Number(v) => match v.as_i64() {
            Some(n) => ("JsonInt", vec![Value::Int(n)]),
            None => ("JsonNum", vec![Value::Text(v.to_string())]),
        },
        J::String(v) => ("JsonStr", vec![Value::Text(v)]),
        J::Array(v) => ("JsonArr", vec![Value::List(v.into_iter().map(from_json).collect())]),
        J::Object(v) => (
            "JsonObj",
            vec![Value::List(
                v.into_iter()
                    .map(|(key, value)| Value::Record("JsonEntry".into(), vec![("key".into(), Value::Text(key)), ("value".into(), from_json(value))]))
                    .collect(),
            )],
        ),
    };
    Value::Variant(tag.into(), args)
}

fn to_json(v: &Value) -> Result<serde_json::Value, String> {
    use serde_json::Value as J;
    let Value::Variant(tag, args) = v else { return Err("expected Json".into()) };
    match (tag.as_str(), args.as_slice()) {
        ("JsonNull", []) => Ok(J::Null),
        ("JsonBool", [Value::Bool(v)]) => Ok(J::Bool(*v)),
        ("JsonInt", [Value::Int(v)]) => Ok(J::Number((*v).into())),
        ("JsonNum", [Value::Text(v)]) => match serde_json::from_str::<J>(v) {
            Ok(J::Number(n)) => Ok(J::Number(n)),
            _ => Err("JsonNum must contain a valid JSON number".into()),
        },
        ("JsonStr", [Value::Text(v)]) => Ok(J::String(v.clone())),
        ("JsonArr", [Value::List(v)]) => v.iter().map(to_json).collect::<Result<Vec<_>, _>>().map(J::Array),
        ("JsonObj", [Value::List(v)]) => {
            let mut object = serde_json::Map::new();
            for entry in v {
                let Value::Record(_, fields) = entry else { return Err("expected JsonEntry".into()) };
                let key = fields.iter().find(|(k, _)| k == "key").map(|(_, v)| v);
                let value = fields.iter().find(|(k, _)| k == "value").map(|(_, v)| v);
                let (Some(Value::Text(key)), Some(value)) = (key, value) else { return Err("expected JsonEntry".into()) };
                object.insert(key.clone(), to_json(value)?);
            }
            Ok(J::Object(object))
        }
        _ => Err("invalid Json value".into()),
    }
}

pub(crate) fn parse(text: &str) -> Value {
    result(serde_json::from_str::<serde_json::Value>(text).map(from_json).map_err(|e| error(e.to_string(), e.line(), e.column(), "$".into())))
}

pub(crate) fn call(member: &str, value: &Value, items: &[Item]) -> Result<Value, String> {
    if member == "parse" {
        return match value {
            Value::Text(t) => Ok(parse(t)),
            _ => Err("json.parse requires Text".into()),
        };
    }
    let j = to_json(value)?;
    match member {
        "encode" => Ok(Value::Text(j.to_string())),
        "encode_pretty" => serde_json::to_string_pretty(&j).map(Value::Text).map_err(|e| e.to_string()),
        _ => {
            let Some(name) = member.strip_prefix("decode_") else { return Err(format!("unknown json binding {member}")) };
            let ty = TypeExpr { name: name.into(), args: vec![], span: Span::default() };
            Ok(result(crate::schema::Types::new(items).decode(&ty, &j, "$").map_err(|message| {
                let path = message.strip_prefix("at `").and_then(|s| s.split_once('`')).map(|(p, _)| p.to_owned()).unwrap_or_else(|| "$".into());
                error(message, 0, 0, path)
            })))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_round_trip_and_sorted_keys() {
        let input = r#"{"z":[null,true,-12,1.234567890123456789,1e999],"a":"hello"}"#;
        let Value::Variant(tag, values) = parse(input) else { panic!() };
        assert_eq!(tag, "Ok");
        let encoded = call("encode", &values[0], &[]).unwrap();
        let Value::Text(text) = encoded else { panic!() };
        assert!(text.starts_with(r#"{"a":"hello","z":"#));
        assert!(text.contains("1.234567890123456789"));
        assert_eq!(parse(&text), Value::Variant(tag, values));
    }

    #[test]
    fn boundary_knows_json_types() {
        let ty = TypeExpr { name: "Json".into(), args: vec![], span: Span::default() };
        let value = crate::schema::Types::new(&[]).decode(&ty, &serde_json::json!({"JsonInt": 42}), "$").unwrap();
        assert_eq!(value, Value::Variant("JsonInt".into(), vec![Value::Int(42)]));
    }

    #[test]
    fn invalid_number_is_not_encoded_as_text() {
        let v = Value::Variant("JsonNum".into(), vec![Value::Text("null".into())]);
        assert!(call("encode", &v, &[]).is_err());
    }

    #[test]
    fn syntax_errors_have_positions() {
        for input in ["{\n\"x\":", r#""\q""#] {
            let Value::Variant(tag, values) = parse(input) else { panic!() };
            assert_eq!(tag, "Err");
            let Value::Record(_, fields) = &values[0] else { panic!() };
            for key in ["line", "column"] {
                assert!(matches!(fields.iter().find(|(k, _)| k == key), Some((_, Value::Int(n))) if *n > 0));
            }
        }
    }
}
