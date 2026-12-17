//! Pure text encodings. Decoders reject malformed input and invalid UTF-8.
use crate::interp::Value;
use base64::{engine::general_purpose::STANDARD, Engine};

fn digit(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err("invalid hex digit".into()),
    }
}

fn decode(member: &str, value: &Value) -> Result<String, String> {
    let bytes = match (member, value) {
        ("utf8_decode", Value::List(values)) => values
            .iter()
            .map(|v| match v {
                Value::Int(n) => u8::try_from(*n).map_err(|_| "byte outside 0..255".to_string()),
                _ => Err("expected integer byte".into()),
            })
            .collect::<Result<Vec<_>, _>>()?,
        ("base64_decode", Value::Text(s)) => STANDARD.decode(s).map_err(|e| e.to_string())?,
        ("hex_decode", Value::Text(s)) => {
            if s.len() % 2 != 0 {
                return Err("odd hex length".into());
            }
            s.as_bytes().as_chunks::<2>().0.iter().map(|p| Ok(digit(p[0])? * 16 + digit(p[1])?)).collect::<Result<Vec<_>, String>>()?
        }
        ("url_decode", Value::Text(s)) => {
            let mut input = s.bytes();
            let mut out = Vec::new();
            while let Some(b) = input.next() {
                out.push(if b == b'%' {
                    let hi = input.next().ok_or("incomplete percent escape")?;
                    let lo = input.next().ok_or("incomplete percent escape")?;
                    digit(hi)? * 16 + digit(lo)?
                } else {
                    b
                });
            }
            out
        }
        _ => return Err("invalid encoding argument".into()),
    };
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

pub(crate) fn call(member: &str, value: &Value) -> Value {
    if member.ends_with("_decode") {
        return match decode(member, value) {
            Ok(s) => Value::Variant("Ok".into(), vec![Value::Text(s)]),
            Err(s) => Value::Variant("Err".into(), vec![Value::Text(s)]),
        };
    }
    let Value::Text(s) = value else { unreachable!("checked text argument") };
    match member {
        "base64_encode" => Value::Text(STANDARD.encode(s)),
        "hex_encode" => Value::Text(s.bytes().map(|b| format!("{b:02x}")).collect()),
        "url_encode" => Value::Text(
            s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect(),
        ),
        "utf8_encode" => Value::List(s.bytes().map(|b| Value::Int(b.into())).collect()),
        _ => unreachable!("checked encoding binding"),
    }
}
