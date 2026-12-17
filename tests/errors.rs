use std::{collections::BTreeSet, fs, path::Path, process::Command};

#[test]
fn catalogue_matches_schema_and_explain_pages() {
    let output = Command::new(env!("CARGO_BIN_EXE_tato")).args(["errors", "--json"]).output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let schema = serde_json::from_str(include_str!("../docs/errors.schema.json")).unwrap();
    jsonschema::validator_for(&schema).unwrap().validate(&value).unwrap();
    let rows = value.as_array().unwrap();
    let codes: Vec<_> = rows.iter().map(|r| r["code"].as_str().unwrap()).collect();
    assert!(codes.windows(2).all(|w| w[0] < w[1]));
    let pages: BTreeSet<_> = fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/explain"))
        .unwrap()
        .map(|p| p.unwrap().path().file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    assert_eq!(codes.iter().map(|c| c.to_string()).collect::<BTreeSet<_>>(), pages);
    for row in rows {
        let c = tato::explain::lookup(row["code"].as_str().unwrap()).unwrap();
        assert_eq!(row["slug"], c.slug);
        assert_eq!(row["has_fix"], !c.text.contains("There is no mechanical fix"));
    }
    let main = rows.iter().find(|r| r["code"] == "E0210").unwrap();
    assert_eq!(main["phase"], "runtime");
    assert_eq!(main["has_fix"], true);
    let human = Command::new(env!("CARGO_BIN_EXE_tato")).arg("errors").output().unwrap();
    assert!(human.status.success());
    let human = String::from_utf8(human.stdout).unwrap();
    for c in codes {
        assert!(human.contains(c));
    }
}

#[test]
fn every_source_code_is_catalogued() {
    fn visit(path: &Path) {
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(&path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let src = fs::read_to_string(&path).unwrap();
                // Include references in helpers and comments, not just direct constructor calls.
                for bytes in src.as_bytes().windows(5) {
                    if bytes[0] == b'E' && bytes[1..].iter().all(u8::is_ascii_digit) {
                        let code = std::str::from_utf8(bytes).unwrap();
                        assert!(tato::explain::lookup(code).is_some(), "{}: uncatalogued {code}", path.display());
                    }
                }
            }
        }
    }
    visit(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
}

#[test]
fn errors_rejects_arguments_and_unknown_flags() {
    for args in [["errors", "file.tato"], ["errors", "--bogus"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
}
