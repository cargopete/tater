use std::process::Command;

#[test]
fn five_mutation_kinds_preserve_the_oracle() {
    let src = "fn f(x: Int) -> Int requires x > 0 { if x == 1 { x + 1 } else { x - 1 } }\nmachine M { states A, B initial A final B on go: A -> B }";
    let (items, diags) = tato::check_source(src);
    assert!(diags.is_empty(), "{diags:?}");
    let ms = tato::mutate::candidates(src, &items.unwrap(), "*");
    for replacement in ["!=", "-", "+", "", "!(x == 1)", "A"] {
        assert!(ms.iter().any(|m| m.replacement == replacement), "missing {replacement}");
    }
    for m in ms {
        assert!(tato::check_source(&m.apply(src)).0.is_some());
    }
}

#[test]
fn survivors_filter_and_source_preservation() {
    let path = std::env::temp_dir().join(format!("tato-mutate-{}.tato", std::process::id()));
    let src = "fn missed(x: Int) -> Int { x + 1 }\nfn caught(x: Int) -> Int { x + 1 }\ntest \"catches\" { assert(caught(1) == 2) }";
    std::fs::write(&path, src).unwrap();
    let run = |glob: &str| Command::new(env!("CARGO_BIN_EXE_tato")).args(["mutate", path.to_str().unwrap(), "--fn", glob]).output().unwrap();
    let out = run("*");
    assert_eq!(out.status.code(), Some(1), "{:?}", out);
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("survivor missed:1: -+ +-"), "{text}");
    assert!(text.contains("1/2 survivors"), "{text}");
    assert!(run("caught").status.success());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), src);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn failing_baseline_is_not_reported_as_mutation_success() {
    let out = Command::new(env!("CARGO_BIN_EXE_tato")).args(["mutate", "tests/golden/type_mismatch.tato"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr).unwrap().contains("baseline"));
}
