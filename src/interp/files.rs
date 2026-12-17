use super::Value;
use cap_std::fs::{Dir, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

pub(super) fn result(r: io::Result<Value>) -> Value {
    match r {
        Ok(v) => Value::Variant("Ok".into(), vec![v]),
        Err(e) => Value::Variant("Err".into(), vec![Value::Text(e.to_string())]),
    }
}

pub(super) fn input(enabled: bool, member: &str) -> io::Result<Value> {
    if !enabled {
        return Err(io::Error::other("stdin unavailable"));
    }
    let mut text = String::new();
    if member == "read_line" {
        io::stdin().read_line(&mut text)?;
    } else {
        io::stdin().read_to_string(&mut text)?;
    }
    Ok(Value::Text(text))
}

fn text(v: &Value) -> &str {
    let Value::Text(s) = v else { unreachable!("checked Text argument") };
    s
}

pub(super) fn path(member: &str, args: &[Value]) -> Value {
    let p = Path::new(text(&args[0]));
    let part = match member {
        "join" => return Value::Text(p.join(text(&args[1])).to_string_lossy().into_owned()),
        "dirname" => p.parent().map(Path::as_os_str),
        "basename" => p.file_name(),
        "extension" => p.extension(),
        _ => unreachable!(),
    };
    Value::Text(part.unwrap_or_default().to_string_lossy().into_owned())
}

// Resolve each operation relative to the granted handle, including during symlink traversal.
pub(super) fn call(root: Option<&Dir>, member: &str, args: &[Value]) -> io::Result<Value> {
    let dir = root.ok_or_else(|| io::Error::other("filesystem access requires --fs-root"))?;
    let p = text(&args[0]);
    match member {
        "read" => return dir.read_to_string(p).map(Value::Text),
        "read_bytes" => return Ok(Value::List(dir.read(p)?.into_iter().map(|b| Value::Int(b.into())).collect())),
        "write" => dir.write(p, text(&args[1]))?,
        "append" => dir.open_with(p, OpenOptions::new().create(true).append(true))?.write_all(text(&args[1]).as_bytes())?,
        "mkdir" => dir.create_dir(p)?,
        "remove" => dir.remove_file(p)?,
        "exists" => return dir.try_exists(p).map(Value::Bool),
        "list_dir" => {
            let mut names = vec![];
            for entry in dir.read_dir(p)? {
                names.push(entry?.file_name().into_string().map_err(|_| io::Error::other("non-UTF-8 filename"))?);
            }
            names.sort();
            return Ok(Value::List(names.into_iter().map(Value::Text).collect()));
        }
        _ => unreachable!(),
    }
    Ok(Value::Unit)
}
