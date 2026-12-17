use crate::interp::Value;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Compiled(pub Arc<regex::Regex>);

impl PartialEq for Compiled {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_str() == other.0.as_str()
    }
}

fn option(value: Option<Value>) -> Value {
    match value {
        Some(v) => Value::Variant("Some".into(), vec![v]),
        None => Value::Variant("None".into(), vec![]),
    }
}

fn matched(m: regex::Match<'_>) -> Value {
    Value::Record(
        "Match".into(),
        vec![("text".into(), Value::Text(m.as_str().into())), ("start".into(), Value::Int(m.start() as i64)), ("end".into(), Value::Int(m.end() as i64))],
    )
}

pub(crate) fn call(member: &str, args: &[Value]) -> Option<Value> {
    if member == "compile" {
        let [Value::Text(pattern)] = args else { return None };
        return Some(match regex::Regex::new(pattern) {
            Ok(r) => Value::Variant("Ok".into(), vec![Value::Regex(Compiled(Arc::new(r)))]),
            Err(e) => Value::Variant("Err".into(), vec![Value::Text(e.to_string())]),
        });
    }
    let [Value::Regex(r), Value::Text(text), rest @ ..] = args else { return None };
    let r = &r.0;
    Some(match (member, rest) {
        ("is_match", []) => Value::Bool(r.is_match(text)),
        ("find", []) => option(r.find(text).map(matched)),
        ("find_all", []) => Value::List(r.find_iter(text).map(matched).collect()),
        ("captures", []) => option(r.captures(text).map(|c| Value::List(c.iter().map(|m| option(m.map(|m| Value::Text(m.as_str().into())))).collect()))),
        ("split", []) => Value::List(r.split(text).map(|s| Value::Text(s.into())).collect()),
        ("replace_all", [Value::Text(replacement)]) => Value::Text(r.replace_all(text, replacement.as_str()).into_owned()),
        _ => return None,
    })
}
