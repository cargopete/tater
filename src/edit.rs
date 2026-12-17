//! `tato edit`: replace one item, but only if it is still the text the caller read.
//!
//! The caller names the item and the hash it read. If the item has changed since, nothing is written and the reply
//! carries the current text and hash. If the replacement would leave the file failing to check, nothing is written
//! either. Every byte outside the item's range is copied through untouched.

use crate::ast::Item;
use crate::diag::{render_human, Span};
use crate::parser::parse_ranges;
use std::collections::BTreeSet;

/// FNV-1a over the item's exact bytes (doc comments included), as 16 hex digits.
pub fn hash(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

pub fn item_name(it: &Item) -> String {
    match it {
        Item::Type(t) => t.name.clone(),
        Item::Fn(f) => f.name.clone(),
        Item::Machine(m) => m.name.clone(),
        Item::Rule(r) => r.name.clone(),
        Item::Test(t) => t.name.clone(),
    }
}

/// Every item with its name, byte range and hash. Errors with the rendered syntax error.
pub fn index(file: &str, src: &str) -> Result<Vec<(String, Span, String)>, String> {
    let items = parse_ranges(src).map_err(|d| render_human(&d, file, src))?;
    Ok(items.iter().map(|(it, r)| (item_name(it), *r, hash(&src[r.start..r.end]))).collect())
}

#[derive(Debug)]
pub enum Refusal {
    /// The file, or the replacement, does not parse.
    Syntax(String),
    NotFound(Vec<String>),
    Ambiguous,
    /// The item moved on: its current text and hash.
    Stale {
        text: String,
        hash: String,
    },
    /// The replacement would leave these items failing to check.
    Breaks {
        broken: Vec<String>,
        diagnostics: Vec<String>,
    },
}

pub struct Edited {
    pub new_src: String,
    pub old_hash: String,
    pub new_hash: String,
    /// Items that checked before and would not after (`--dry-run` lists these; a real edit refuses on them).
    pub broken: Vec<String>,
    pub diagnostics: Vec<String>,
}

/// Items that carry a diagnostic, by name; `<file>` for one that belongs to none.
fn failing(file: &str, src: &str) -> BTreeSet<String> {
    let (_, diags) = crate::check_source(src);
    let ranges = index(file, src).unwrap_or_default();
    diags
        .iter()
        .map(|d| ranges.iter().find(|(_, r, _)| r.start <= d.span.start && d.span.start < r.end).map(|(n, _, _)| n.clone()).unwrap_or_else(|| "<file>".into()))
        .collect()
}

/// Replace `name` with `with`, if its hash is `expect`. Pure: the caller writes `new_src`.
/// With `check_only`, a replacement that breaks things is returned in `broken` rather than refused.
pub fn edit(file: &str, src: &str, name: &str, expect: &str, with: &str, check_only: bool) -> Result<Edited, Refusal> {
    let idx = index(file, src).map_err(Refusal::Syntax)?;
    let hits: Vec<_> = idx.iter().filter(|(n, _, _)| n == name).collect();
    let (_, range, old_hash) = match hits.as_slice() {
        [] => return Err(Refusal::NotFound(idx.iter().map(|(n, _, _)| n.clone()).collect())),
        [one] => (*one).clone(),
        _ => return Err(Refusal::Ambiguous),
    };
    if old_hash != expect {
        return Err(Refusal::Stale { text: src[range.start..range.end].to_string(), hash: old_hash });
    }
    let with = with.trim();
    let parsed = parse_ranges(with).map_err(|d| Refusal::Syntax(format!("replacement: {}", render_human(&d, "<--with>", with))))?;
    match parsed.as_slice() {
        [(it, r)] if r.start == 0 && item_name(it) == name => {}
        [(it, _)] if item_name(it) != name => {
            return Err(Refusal::Syntax(format!("replacement defines `{}`, not `{}`", item_name(it), name)));
        }
        _ => return Err(Refusal::Syntax(format!("replacement must be exactly one item, `{}`", name))),
    }
    let new_src = format!("{}{}{}", &src[..range.start], with, &src[range.end..]);
    let before = failing(file, src);
    let after = failing(file, &new_src);
    let mut broken: Vec<String> = after.difference(&before).cloned().collect();
    if after.contains(name) && !broken.iter().any(|b| b == name) {
        broken.push(name.to_string());
    }
    broken.sort();
    let (_, diags) = crate::check_source(&new_src);
    let diagnostics = diags.iter().map(|d| render_human(d, file, &new_src)).collect();
    let new_hash = hash(with);
    if !broken.is_empty() && !check_only {
        return Err(Refusal::Breaks { broken, diagnostics });
    }
    Ok(Edited { new_src, old_hash, new_hash, broken, diagnostics })
}

/// An exclusive lock beside the file, so that two edits take turns. Released on drop.
pub struct Lock(std::path::PathBuf);

impl Lock {
    pub fn take(path: &std::path::Path) -> Result<Lock, String> {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".lock");
        let lock = path.with_file_name(name);
        for _ in 0..500 {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&lock) {
                Ok(_) => return Ok(Lock(lock)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => std::thread::sleep(std::time::Duration::from_millis(10)),
                Err(e) => return Err(format!("cannot lock {}: {}", lock.display(), e)),
            }
        }
        Err(format!("{} is held; if no `tato edit` is running, delete it", lock.display()))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Write by renaming a sibling over the file, so a reader never sees half of it.
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(name);
    std::fs::write(&tmp, text)?;
    if let Ok(m) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, m.permissions());
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}
