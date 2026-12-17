use super::{Ctrl, Value, R};
use crate::diag::{Assertion, Diag, Span};

pub(super) fn check(name: &str, args: &[Value], span: Span) -> R {
    let actual = &args[0];
    let (expected, diff) = match name {
        "assert_eq" => {
            if actual == &args[1] {
                return Ok(Value::Unit);
            }
            let mut changes = vec![];
            differences(actual, &args[1], "$", &mut changes);
            (args[1].debug(), changes.join("\n"))
        }
        "assert_ne" => {
            if actual != &args[1] {
                return Ok(Value::Unit);
            }
            (args[1].debug(), "values are equal".into())
        }
        "assert_contains" => {
            let found = match (actual, &args[1]) {
                (Value::List(xs), needle) => xs.contains(needle),
                (Value::Text(s), Value::Text(needle)) => s.contains(needle),
                _ => unreachable!("checked container type"),
            };
            if found {
                return Ok(Value::Unit);
            }
            (args[1].debug(), "value not found in container".into())
        }
        _ => {
            let tag = match name {
                "assert_ok" => "Ok",
                "assert_err" => "Err",
                "assert_some" => "Some",
                "assert_none" => "None",
                _ => unreachable!(),
            };
            if matches!(actual, Value::Variant(n, _) if n == tag) {
                return Ok(Value::Unit);
            }
            (tag.into(), format!("expected variant {tag}"))
        }
    };
    let actual = actual.debug();
    let mut d = Diag::new("E0405", span, format!("{name} failed\n  expected: {expected}\n    actual: {actual}\n{diff}"));
    d.assertion = Some(Box::new(Assertion { expected, actual, diff }));
    Err(Ctrl::Fail(d))
}

// Record fields are sorted by name when evaluated. Equal constructors have equal arity.
fn differences(actual: &Value, expected: &Value, path: &str, out: &mut Vec<String>) {
    match (actual, expected) {
        (Value::Record(a, xs), Value::Record(b, ys)) if a == b => {
            for ((field, x), (_, y)) in xs.iter().zip(ys) {
                differences(x, y, &format!("{path}.{field}"), out);
            }
        }
        (Value::Variant(a, xs), Value::Variant(b, ys)) if a == b => {
            for (i, (x, y)) in xs.iter().zip(ys).enumerate() {
                differences(x, y, &format!("{path}.{a}[{i}]"), out);
            }
        }
        (Value::List(xs), Value::List(ys)) => {
            if xs.len() != ys.len() {
                out.push(format!("{path}.length: expected {}, got {}", ys.len(), xs.len()));
            }
            for (i, (x, y)) in xs.iter().zip(ys).enumerate() {
                differences(x, y, &format!("{path}[{i}]"), out);
            }
        }
        _ if actual != expected => out.push(format!("{path}: expected {}, got {}", expected.debug(), actual.debug())),
        _ => {}
    }
}
