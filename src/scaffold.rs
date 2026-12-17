//! `tato new`: writes `examples/hello-tot`, which is compiled into the binary, under a new name.

use std::fs;
use std::io::ErrorKind;
use std::path::Path;

const MAIN: &str = include_str!("../examples/hello-tot/main.tato");
const README: &str = include_str!("../examples/hello-tot/README.md");
const GITIGNORE: &str = include_str!("../examples/hello-tot/.gitignore");

fn is_project_name(n: &str) -> bool {
    n.starts_with(char::is_alphanumeric) && n.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_')
}

/// Create the project directory `path`, named after its last component. Anything already at `path` is left alone.
pub fn create(path: &Path) -> Result<(), String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| is_project_name(n))
        .ok_or_else(|| format!("`{}` is not a project name; use letters, digits, `-` and `_`, starting with a letter or digit", path.display()))?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
    }
    fs::create_dir(path).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => format!("`{}` already exists; choose another name", path.display()),
        _ => format!("cannot create {}: {}", path.display(), e),
    })?;
    let readme = README.replacen("hello-tot", name, 1);
    let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nentry = \"main.tato\"\neffects = [\"io\"]\n");
    for (file, text) in [("tato.toml", manifest.as_str()), ("main.tato", MAIN), ("README.md", readme.as_str()), (".gitignore", GITIGNORE)] {
        let p = path.join(file);
        fs::write(&p, text).map_err(|e| format!("cannot write {}: {}", p.display(), e))?;
    }
    Ok(())
}
