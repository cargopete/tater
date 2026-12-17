//! Package resolution. Only explicit lock updates may contact a Git remote.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use tato::check::{Policy, EFFECTS};

type Result<T> = std::result::Result<T, String>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    package: Package,
    #[serde(default)]
    dependencies: BTreeMap<String, Dependency>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    name: String,
    version: String,
    entry: PathBuf,
    #[serde(default)]
    effects: Vec<String>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
enum Dependency {
    Path { path: PathBuf },
    Git { git: String, rev: String },
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Pin {
    source: Dependency,
    version: String,
    sha256: String,
    // Keep Git inputs in the lock so a fresh checkout can build without Git.
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot: Option<Snapshot>,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    manifest: String,
    entry: String,
}

type Lock = BTreeMap<String, Pin>;

#[derive(Default)]
pub struct Project {
    pub src: String,
    pub policies: Vec<Policy>,
}

struct Resolver {
    root: PathBuf,
    update: bool,
    old: Lock,
    pins: Lock,
    paths: BTreeMap<String, PathBuf>,
    visiting: BTreeSet<String>,
    project: Project,
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn manifest(text: &str) -> Result<Manifest> {
    let m: Manifest = toml::from_str(text).map_err(|e| format!("invalid tato.toml: {e}"))?;
    let p = &m.package;
    if p.name.is_empty() || p.version.is_empty() || p.entry.as_os_str().is_empty() || p.entry.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err("expected package name, version and a relative entry inside the package".into());
    }
    for e in &p.effects {
        if !EFFECTS.contains(&e.as_str()) {
            return Err(format!("unknown effect `{e}`"));
        }
    }
    Ok(m)
}

fn fetch(root: &Path, url: &str, rev: &str) -> Result<Snapshot> {
    if rev.len() != 40 || !rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("rev must be a full Git commit hash".into());
    }
    let repo = tempfile::tempdir_in(root).map_err(|e| e.to_string())?;
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .current_dir(root)
            .env("GIT_ALLOW_PROTOCOL", "https:ssh:file")
            .env("GIT_TERMINAL_PROMPT", "0")
            .arg("--git-dir")
            .arg(repo.path())
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(format!("git {} failed for {rev}", args[0]));
        }
        String::from_utf8(out.stdout).map_err(|e| e.to_string())
    };
    git(&["init", "--bare", "--template="])?;
    git(&["fetch", "--no-tags", "--depth=1", "--", url, rev])?;
    let text = git(&["cat-file", "blob", &format!("{rev}:tato.toml")])?;
    let m = manifest(&text)?;
    let entry = git(&["cat-file", "blob", &format!("{rev}:{}", m.package.entry.display())])?;
    Ok(Snapshot { manifest: text, entry })
}

impl Resolver {
    fn visit(&mut self, dir: &Path, expected: Option<(&str, &Dependency)>) -> Result<()> {
        let snapshot = match expected {
            Some((name, Dependency::Git { git, rev })) => Some(if self.update {
                fetch(dir, git, rev)?
            } else {
                let pin = self.old.get_mut(name).ok_or("missing lock entry (run tato lock to review dependencies)")?;
                pin.snapshot.take().ok_or("missing Git snapshot")?
            }),
            _ => None,
        };
        let text = match &snapshot {
            Some(s) => s.manifest.clone(),
            None => read(&dir.join("tato.toml"))?,
        };
        let m = manifest(&text)?;
        let p = m.package;
        let name = &p.name;
        if !self.visiting.insert(name.clone()) {
            return Err(format!("dependency cycle at {name}"));
        }
        let entry = match &snapshot {
            Some(s) => s.entry.clone(),
            None => read(&dir.join(&p.entry))?,
        };
        if let Some((want, source)) = expected {
            if want != name {
                return Err(format!("manifest names package {name}"));
            }
            let mut hash = Sha256::new();
            hash.update((text.len() as u64).to_be_bytes());
            hash.update(&text);
            hash.update(&entry);
            let pin = Pin { source: source.clone(), version: p.version, sha256: format!("{:x}", hash.finalize()), snapshot };
            if !self.update {
                let old = self.old.get(name).ok_or("missing lock entry (run tato lock to review dependencies)")?;
                if old.source != pin.source || old.sha256 != pin.sha256 || old.version != pin.version {
                    return Err("content or source differs from tato.lock".into());
                }
            }
            self.pins.insert(name.clone(), pin);
        }
        // Reject incomplete items before joining files so they cannot cross a policy boundary.
        if !self.update {
            tato::parser::parse(&entry).map_err(|e| format!("{}: {} {}", p.entry.display(), e.code, e.message))?;
        }
        self.project.policies.push(Policy { start: self.project.src.len(), name: name.clone(), effects: p.effects });
        self.project.src.push_str(&entry);
        self.project.src.push('\n');
        for (child, source) in &m.dependencies {
            if self.visiting.contains(child) {
                return Err(format!("dependency cycle at {child}"));
            }
            let path = match source {
                Dependency::Path { path } => {
                    if matches!(expected, Some((_, Dependency::Git { .. }))) || path.is_absolute() {
                        return Err(format!("{child}: path dependencies require a local package and a relative path"));
                    }
                    dir.join(path).canonicalize().map_err(|e| format!("{child}: {e}"))?
                }
                Dependency::Git { .. } => self.root.clone(),
            };
            if let Some(pin) = self.pins.get(child) {
                let same = match source {
                    Dependency::Path { .. } => self.paths.get(child) == Some(&path),
                    Dependency::Git { .. } => pin.source == *source,
                };
                if !same {
                    return Err(format!("ambiguous dependency {child}"));
                }
                continue;
            }
            if matches!(source, Dependency::Path { .. }) {
                self.paths.insert(child.clone(), path.clone());
            }
            self.visit(&path, Some((child, source))).map_err(|e| format!("{child}: {e}"))?;
        }
        self.visiting.remove(name);
        Ok(())
    }
}

pub fn load(dir: &Path, update: bool) -> Result<Project> {
    let root = dir.canonicalize().map_err(|e| e.to_string())?;
    let file = root.join("tato.lock");
    let old = if update || !file.exists() { Lock::new() } else { serde_json::from_str(&read(&file)?).map_err(|e| format!("invalid tato.lock: {e}"))? };
    let mut r = Resolver { root: root.clone(), update, old, pins: Lock::new(), paths: BTreeMap::new(), visiting: BTreeSet::new(), project: Project::default() };
    r.visit(&root, None)?;
    if update {
        let lock = serde_json::to_string_pretty(&r.pins).map_err(|e| e.to_string())?;
        let mut temp = tempfile::NamedTempFile::new_in(&root).map_err(|e| e.to_string())?;
        writeln!(temp, "{lock}").map_err(|e| e.to_string())?;
        temp.persist(file).map_err(|e| e.to_string())?;
    } else if r.old.len() != r.pins.len() {
        return Err("stale dependencies in tato.lock".into());
    }
    Ok(r.project)
}
