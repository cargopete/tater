//! The language was renamed from tato to Tater. The old name must not leak into anything a user reads:
//! CLI usage, every explain page, check/run/test/view/fix output, or the README. CHANGELOG.md keeps the note.

use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn output(args: &[&str]) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_tater")).args(args).current_dir(root()).output().unwrap();
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// Case-insensitive, on word boundaries, so `potatoes` and `tater` pass and `tato`, `Tato`, `.tato` do not.
fn old_name_lines(text: &str) -> Vec<String> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    text.lines()
        .filter(|line| {
            let lower = line.to_lowercase();
            lower.match_indices("tato").any(|(i, _)| {
                let before = lower[..i].chars().next_back().is_none_or(|c| !is_word(c));
                let after = lower[i + 4..].chars().next().is_none_or(|c| !is_word(c));
                before && after
            })
        })
        .map(String::from)
        .collect()
}

#[test]
fn detector_catches_the_old_name() {
    assert_eq!(old_name_lines("tato check\nrun foo.tato\nTATO\nok"), vec!["tato check", "run foo.tato", "TATO"]);
    assert!(old_name_lines("tater, potatoes, tatoo, stato, tato_x").is_empty());
}

#[test]
fn cli_output_never_says_tato() {
    let mut runs: Vec<Vec<&str>> = vec![
        vec![],
        vec!["--help"],
        vec!["explain", "E9999"],
        vec!["check", "missing.tater"],
        vec!["check", "examples/shop.tater"],
        vec!["test", "examples/shop.tater"],
        vec!["run", "examples/shop.tater"],
        vec!["view", "examples/shop.tater", "--mermaid"],
        vec!["check", "tests/golden/shop.tater"],
        vec!["check", "tests/golden/shop.tater", "--json"],
        vec!["fix", "tests/golden/shop.tater", "--dry-run"],
        vec!["test", "tests/runtime/contract_fail.tater", "--json"],
    ];
    for c in tater::explain::CODES {
        runs.push(vec!["explain", c.code]);
    }
    for args in &runs {
        let bad = old_name_lines(&output(args));
        assert!(bad.is_empty(), "`tater {}` printed the old name: {:?}", args.join(" "), bad);
    }
}

#[test]
fn readme_never_says_tato() {
    let readme = std::fs::read_to_string(root().join("README.md")).unwrap();
    assert_eq!(old_name_lines(&readme), Vec::<String>::new());
    let changelog = std::fs::read_to_string(root().join("CHANGELOG.md")).unwrap();
    assert!(!old_name_lines(&changelog).is_empty(), "CHANGELOG.md should keep the rename note");
}
