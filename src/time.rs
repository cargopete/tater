use crate::interp::Value;
use chrono::{DateTime, Datelike, NaiveDate, SecondsFormat, TimeDelta, Utc};

fn instant(v: &Value) -> Result<DateTime<Utc>, String> {
    if let Value::Variant(n, fields) = v {
        if n == "$Instant" {
            if let Some(Value::Text(s)) = fields.first() {
                return DateTime::parse_from_rfc3339(s).map(|d| d.to_utc()).map_err(|e| e.to_string());
            }
        }
    }
    Err("expected Instant".into())
}

fn wrap(d: DateTime<Utc>) -> Value {
    Value::Variant("$Instant".into(), vec![Value::Text(d.to_rfc3339_opts(SecondsFormat::AutoSi, true))])
}

fn duration(d: TimeDelta) -> Value {
    Value::Variant("$Duration".into(), vec![Value::Int(d.num_seconds()), Value::Int(d.subsec_nanos().into())])
}

fn delta(v: &Value) -> Result<TimeDelta, String> {
    match v {
        Value::Variant(n, f) if n == "$Duration" => match f.as_slice() {
            [Value::Int(s), Value::Int(ns)] => {
                TimeDelta::try_seconds(*s).and_then(|d| d.checked_add(&TimeDelta::nanoseconds(*ns))).ok_or_else(|| "duration out of range".into())
            }
            _ => Err("expected Duration".into()),
        },
        _ => Err("expected Duration".into()),
    }
}

fn result(r: Result<DateTime<Utc>, String>) -> Value {
    match r {
        Ok(d) => Value::Variant("Ok".into(), vec![wrap(d)]),
        Err(e) => Value::Variant("Err".into(), vec![Value::Text(e)]),
    }
}

pub(crate) fn call(name: &str, args: &[Value]) -> Result<Value, String> {
    Ok(match (name, args) {
        ("parse_rfc3339", [Value::Text(s)]) => result(DateTime::parse_from_rfc3339(s).map(|d| d.to_utc()).map_err(|e| e.to_string())),
        ("parse_date", [Value::Text(s)]) => result(NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|e| e.to_string()).and_then(|d| {
            if d.format("%Y-%m-%d").to_string() != *s {
                return Err("expected YYYY-MM-DD".into());
            }
            Ok(d.and_hms_opt(0, 0, 0).unwrap().and_utc())
        })),
        ("from_unix", [Value::Int(s)]) => result(DateTime::from_timestamp(*s, 0).ok_or_else(|| "timestamp out of range".into())),
        ("format_rfc3339", [v]) => Value::Text(instant(v)?.to_rfc3339_opts(SecondsFormat::AutoSi, true)),
        ("duration", [Value::Int(s)]) => duration(TimeDelta::try_seconds(*s).ok_or("duration out of range")?),
        ("seconds", [v]) => Value::Int(delta(v)?.num_seconds()),
        ("add", [a, b]) => result(instant(a)?.checked_add_signed(delta(b)?).ok_or_else(|| "timestamp out of range".into())),
        ("diff", [a, b]) => duration(instant(a)? - instant(b)?),
        ("weekday", [v]) => Value::Int(instant(v)?.weekday().number_from_monday().into()),
        _ => return Err(format!("invalid time.{name} call")),
    })
}
