//! Persistent successful test results. Cache failures never prevent execution.
use crate::{ast::Item, lexer::Tok};
use std::{
    collections::BTreeSet,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
};

pub struct Cache {
    dir: PathBuf,
    engine: u64,
}

fn hash(value: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

impl Cache {
    pub fn for_file(file: &Path) -> Option<Self> {
        let parent = file.canonicalize().ok()?.parent()?.to_path_buf();
        let git = std::process::Command::new("git").args(["rev-parse", "--path-format=absolute", "--git-common-dir"]).current_dir(&parent).output().ok();
        let dir = git
            .filter(|o| o.status.success())
            .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()).join("tato-test-cache"))
            .unwrap_or_else(|| parent.join(".tato-test-cache"));
        let engine = hash(std::fs::read(std::env::current_exe().ok()?).ok()?);
        Some(Self { dir, engine })
    }

    pub fn key(&self, src: &str, items: &[Item], test: &crate::ast::Test) -> Option<String> {
        let tokens = crate::lexer::lex(src).ok()?;
        let functions: Vec<_> = items.iter().filter_map(|i| if let Item::Fn(f) = i { Some(f) } else { None }).collect();
        let mut ranges = vec![(test.span.start, test.span.end)];
        let mut seen = BTreeSet::new();
        let mut key = format!("v1:{}\n", self.engine);
        while let Some((start, end)) = ranges.pop() {
            for token in tokens.iter().filter(|t| t.span.start >= start && t.span.end <= end) {
                if let Tok::Ident(name) = &token.tok {
                    // These namespaces are the only host effects in the checked language.
                    if matches!(name.as_str(), "io" | "net" | "time") {
                        return None;
                    }
                    if let Some(f) = functions.iter().find(|f| f.name == *name) {
                        if !f.declared_effects().is_empty() {
                            return None;
                        }
                        if seen.insert(name.clone()) {
                            ranges.push((f.name_span.start, f.body.span.end));
                        }
                    }
                }
                key.push_str(&format!("{:?}\n", token.tok));
            }
        }
        // Types, machines and rules can change semantics without changing a caller.
        for token in &tokens {
            if functions.iter().any(|f| token.span.start >= f.name_span.start && token.span.end <= f.body.span.end)
                || items.iter().any(|i| matches!(i, Item::Test(t) if token.span.start >= t.span.start && token.span.end <= t.span.end))
            {
                continue;
            }
            key.push_str(&format!("{:?}\n", token.tok));
        }
        Some(key)
    }

    pub fn contains(&self, key: &str) -> bool {
        std::fs::read_to_string(self.dir.join(format!("{:016x}", hash(key)))).is_ok_and(|s| s == key)
    }

    pub fn insert(&self, key: &str) {
        // Publish complete immutable entries by rename; readers never observe a partial write.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        let tmp = self.dir.join(format!(".{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        if std::fs::write(&tmp, key).is_ok() {
            let _ = std::fs::rename(&tmp, self.dir.join(format!("{:016x}", hash(key))));
        }
        let _ = std::fs::remove_file(tmp);
    }
}
