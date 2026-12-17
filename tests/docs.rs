use std::fs;
use std::path::Path;

fn check(path: &Path) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            check(&entry.unwrap().path());
        }
        return;
    }
    let bytes = fs::read(path).unwrap();
    let Ok(text) = std::str::from_utf8(&bytes) else { return };
    for (line, text) in text.lines().enumerate() {
        // These claims predate the merged fix-it, benchmark and JIT work.
        for stale in ["not on main yet", "2 of 35", "#76 and #77 are in review", "pete/cranelift-tots"] {
            assert!(!text.contains(stale), "{}:{}: stale status: {}", path.display(), line + 1, text);
        }
    }
}

#[test]
fn docs_do_not_regress_to_pre_merge_status() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for path in ["docs", "site", "examples", "README.md"] {
        check(&root.join(path));
    }
}
