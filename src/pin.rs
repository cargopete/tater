use std::path::Path;
use tato::diag::Diag;

pub fn append<'a>(path: &Path, src: &str, failures: impl IntoIterator<Item = &'a Diag>) {
    let mut updated = src.to_owned();
    for d in failures {
        if d.code != "E0404" {
            continue;
        }
        let Some((name, args)) = d.pin.as_deref() else { continue };
        let call = format!("{}({})", name, args.iter().map(|v| v.debug()).collect::<Vec<_>>().join(", "));
        let title = format!("pinned: {}", call);
        let block = format!("\ntest {:?} {{\n  {}\n}}\n", title, call);
        let (items, _) = tato::check_source(&updated);
        if items.iter().flatten().any(|i| matches!(i, tato::ast::Item::Test(t) if t.name == title)) {
            continue;
        }
        let candidate = format!("{}{}", updated, block);
        if !tato::check_source(&candidate).1.is_empty() {
            eprintln!("cannot pin `{}`: arguments cannot be written as tato literals", name);
            continue;
        }
        updated = candidate;
    }
    if updated != src {
        match std::fs::write(path, &updated) {
            Ok(()) => eprintln!("pinned regression tests in {}", path.display()),
            Err(e) => eprintln!("cannot pin in {}: {}", path.display(), e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tato::{diag::Span, interp::Value};

    #[test]
    fn unwritable_argument_leaves_file_unchanged() {
        let path = std::env::temp_dir().join(format!("tato-pin-unwritable-{}.tato", std::process::id()));
        let src = "fn broken(x: Text) -> Int ensures result > 0 { 0 }\n";
        std::fs::write(&path, src).unwrap();
        let mut d = Diag::new("E0404", Span::default(), "failed");
        d.pin = Some(Box::new(("broken".into(), vec![Value::Text("\0".into())])));
        append(&path, src, [&d]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), src);
        std::fs::remove_file(path).unwrap();
    }
}
