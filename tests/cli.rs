//! End-to-end tests of the `tato` binary: commands, flags and exit codes.

use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn tmp_copy(src: &str, name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tato-test-{}-{}", std::process::id(), name));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("shop.tato");
    std::fs::copy(root().join(src), &p).unwrap();
    p
}

#[test]
fn check_ok_and_error_exit_codes() {
    let (c, out, _) = tato(&["check", "examples/shop.tato"]);
    assert_eq!(c, 0);
    assert!(out.starts_with("ok: shop.tato"));
    let (c, _, err) = tato(&["check", "tests/golden/type_mismatch.tato"]);
    assert_eq!(c, 1);
    assert!(err.contains("error[E0201] type-mismatch"));
    assert!(err.contains("tato explain E0201"));
}

#[test]
fn check_json_matches_golden() {
    let (c, out, _) = tato(&["check", "tests/golden/shop.tato", "--json"]);
    assert_eq!(c, 1);
    assert_eq!(out, std::fs::read_to_string(root().join("tests/golden/shop.json")).unwrap());
    let (c, out, _) = tato(&["check", "--json", "examples/shop.tato"]);
    assert_eq!(c, 0);
    assert_eq!(out, "{\"summary\":{\"errors\":0,\"warnings\":0,\"ok\":true}}\n");
}

#[test]
fn test_command_text_and_json() {
    let (c, out, _) = tato(&["test", "examples/shop.tato"]);
    assert_eq!(c, 0);
    assert!(out.contains("test result: ok. 1 passed; 0 failed"));
    let (c, out, _) = tato(&["test", "tests/runtime/contract_fail.tato", "--json"]);
    assert_eq!(c, 1);
    let lines: Vec<serde_json::Value> = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[0]["status"], "fail");
    assert_eq!(lines[0]["diagnostic"]["code"], "E0403");
    assert_eq!(lines[3]["status"], "pass");
    assert_eq!(lines[4]["summary"]["failed"], 3);
}

#[test]
fn run_command() {
    let (c, out, _) = tato(&["run", "examples/shop.tato"]);
    assert_eq!(c, 0);
    assert!(out.contains("[net.post stub] would POST 500 to https://pay.example/charge"));
    let (c, _, err) = tato(&["run", "tests/runtime/contract_fail.tato"]);
    assert_eq!(c, 1);
    assert!(err.contains("error[E0403] requires-failed"));
    let (c, _, _) = tato(&["run", "tests/golden/never_violated.tato"]);
    assert_eq!(c, 1, "run refuses programs that do not check");
}

#[test]
fn view_shows_shape_not_bodies() {
    let (c, out, _) = tato(&["view", "examples/shop.tato"]);
    assert_eq!(c, 0);
    assert!(out.contains("fn checkout(order: Order, unit: Money, qty: Int) -> Result<Order, Text>  [uses {net}]"));
    assert!(out.contains("  requires qty > 0"));
    assert!(out.contains("  ensures result.cents >= unit.cents"));
    assert!(out.contains("rule \"pricing stays pure\": forbid effect net in \"price_*\""));
    assert!(out.contains("/// Total price for a line item."));
    assert!(out.contains("never Cancelled ~> Shipped"));
    assert!(!out.contains("net.post("), "bodies must not appear");
    assert!(!out.contains("stateDiagram"));
    let (_, out, _) = tato(&["view", "examples/shop.tato", "--mermaid"]);
    assert!(out.contains("stateDiagram-v2\n  [*] --> Draft\n  Draft --> Paid: pay\n"));
}

#[test]
fn explain_command() {
    let (c, out, _) = tato(&["explain", "E0301"]);
    assert_eq!(c, 0);
    assert!(out.starts_with("E0301 effect-not-declared"));
    let (c, _, _) = tato(&["explain", "E9999"]);
    assert_eq!(c, 1);
    let (c, _, _) = tato(&[]);
    assert_eq!(c, 2);
}

#[test]
fn fix_dry_run_then_in_place() {
    let p = tmp_copy("tests/golden/shop.tato", "fix");
    let ps = p.to_str().unwrap();
    let before = std::fs::read_to_string(&p).unwrap();
    let (c, out, _) = tato(&["fix", ps, "--dry-run"]);
    assert_eq!(c, 0);
    assert!(out.contains("+fn checkout(order: Order, unit: Money, qty: Int) -> Result<Order, Text> uses {net} {"));
    assert!(out.contains("-fn checkout(order: Order, unit: Money, qty: Int) -> Result<Order, Text> {"));
    assert_eq!(std::fs::read_to_string(&p).unwrap(), before, "dry run must not write");
    let (c, out, _) = tato(&["fix", ps]);
    assert_eq!(c, 0);
    assert!(out.contains("applied 1 safe edit(s)"));
    let (c, _, _) = tato(&["check", ps]);
    assert_eq!(c, 0);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), std::fs::read_to_string(root().join("examples/shop.tato")).unwrap());
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}

#[test]
fn fix_suggested_goes_on_until_it_checks() {
    let p = tmp_copy("tests/golden/non_exhaustive.tato", "guess");
    let ps = p.to_str().unwrap();
    let (c, out, _) = tato(&["fix", ps, "--suggested"]);
    assert_eq!(c, 0);
    assert!(out.contains("safe or suggested edit(s) to shop.tato"), "{}", out);
    assert_eq!(tato(&["check", ps]).0, 0);
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}

#[test]
fn fix_json_says_what_was_applied_and_what_is_left() {
    let lines = |out: &str| -> Vec<serde_json::Value> { out.lines().map(|l| serde_json::from_str(l).unwrap()).collect() };
    let p = tmp_copy("tests/golden/shop.tato", "fix-json");
    let ps = p.to_str().unwrap();
    let before = std::fs::read_to_string(&p).unwrap();
    let (c, out, _) = tato(&["fix", ps, "--json", "--dry-run"]);
    assert_eq!(c, 0);
    let l = lines(&out);
    assert_eq!(l.len(), 2);
    assert_eq!((&l[0]["applied"]["code"], &l[0]["applied"]["applicability"]), (&"E0301".into(), &"safe".into()));
    assert_eq!(l[0]["applied"]["at"]["line"], lines(&tato(&["check", ps, "--json"]).1)[0]["span"]["start"]["line"]);
    assert_eq!(l[1]["summary"]["ok"], true);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), before, "dry run must not write");
    std::fs::copy(root().join("tests/golden/non_exhaustive.tato"), &p).unwrap();
    let (c, out, _) = tato(&["fix", ps, "--json"]);
    assert_eq!(c, 1);
    let l = lines(&out);
    assert_eq!(l[0]["code"], "E0204", "nothing safe to apply, so straight on to what is left");
    assert_eq!(l[l.len() - 1]["summary"]["errors"], 2);
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}

#[test]
fn grammar_command() {
    for (format, file) in [("ebnf", "tato.ebnf"), ("gbnf", "tato.gbnf"), ("lark", "tato.lark"), ("structural-tag", "tato.structural-tag.json")] {
        let (c, out, _) = tato(&["grammar", format]);
        assert_eq!((c, out), (0, std::fs::read_to_string(root().join("docs/grammar").join(file)).unwrap()), "{}", format);
    }
    let (c, _, err) = tato(&["grammar", "yacc"]);
    assert_eq!(c, 2);
    assert!(err.contains("ebnf, gbnf, lark, structural-tag"));
}

#[test]
fn fix_leaves_suggested_fixes_alone() {
    let p = tmp_copy("tests/golden/non_exhaustive.tato", "sugg");
    let (c, out, err) = tato(&["fix", p.to_str().unwrap()]);
    assert_eq!(c, 1);
    assert!(out.contains("applied 0 safe edit(s)"));
    assert!(err.contains("2 diagnostic(s) remain"));
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}

/// `--jit` never changes what a program does, not even when there is no JIT.
#[test]
#[cfg(not(feature = "jit"))]
fn jit_without_the_feature() {
    for command in ["run", "test"] {
        let (c, out, _) = tato(&[command, "examples/shop.tato"]);
        let (c_jit, out_jit, err) = tato(&[command, "--jit", "examples/shop.tato"]);
        assert_eq!((c, &out), (c_jit, &out_jit));
        assert!(err.contains("--jit is unavailable, using the interpreter"), "{}", err);
        assert!(err.contains("--features jit"), "{}", err);
    }
    let (c, out, err) = tato(&["jit", "examples/shop.tato"]);
    assert_eq!((c, out.as_str()), (2, ""));
    assert!(err.contains("--features jit"), "{}", err);
}

#[test]
fn check_reports_each_todo_as_a_hole_and_still_exits_0() {
    let p = tmp_copy("tests/golden/shop.tato", "holes");
    let ps = p.to_str().unwrap();
    std::fs::write(
        &p,
        "type Shape = Circle(Int) | Dot\n\nfn area(s: Shape, k: Int) -> Int\n  uses { io }\n  requires k > 0\n  ensures result >= 0\n{\n  let z: Text = todo();\n  match s {\n    Circle(r) => todo(),\n    Dot => 0\n  }\n}\n\nfn main() -> Result<Unit, Text> { Ok(()) }\n",
    )
    .unwrap();
    let (c, out, _) = tato(&["check", ps, "--json"]);
    assert_eq!(c, 0, "holes are reported, not errors");
    let l: Vec<serde_json::Value> = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(l.len(), 3);
    assert_eq!(l[2]["summary"]["ok"], true);
    let (a, b) = (&l[0]["hole"], &l[1]["hole"]);
    assert_eq!((&a["fn"], &a["expected"], &a["span"]["start"]["line"]), (&"area".into(), &"Text".into(), &8.into()));
    assert_eq!(a["scope"], serde_json::json!([{"name": "s", "type": "Shape"}, {"name": "k", "type": "Int"}]));
    assert_eq!(
        (&a["effects"], &a["requires"], &a["ensures"]),
        (&serde_json::json!(["io"]), &serde_json::json!(["k > 0"]), &serde_json::json!(["result >= 0"]))
    );
    assert_eq!(b["expected"], "Int");
    assert_eq!(b["scope"][3], serde_json::json!({"name": "r", "type": "Int"}));
    let (c, out, _) = tato(&["check", ps]);
    assert_eq!(c, 0);
    assert!(out.starts_with("ok: shop.tato checks clean (3 items, 2 hole(s))"), "{}", out);
    assert!(out.contains("hole shop.tato:10:18 in fn `area`\n  expected: Int\n  in scope: s: Shape, k: Int, z: Text, r: Int\n"), "{}", out);
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}

#[test]
fn the_e0204_fix_leaves_one_hole_per_inserted_arm() {
    let p = tmp_copy("tests/golden/non_exhaustive.tato", "holes-e0204");
    let ps = p.to_str().unwrap();
    let (_, out, _) = tato(&["check", ps, "--json"]);
    let missing = out.lines().filter(|l| l.contains("\"code\":\"E0204\"")).count();
    assert!(missing > 0);
    tato(&["fix", ps, "--suggested"]);
    let (c, out, _) = tato(&["check", ps, "--json"]);
    assert_eq!(c, 0, "{}", out);
    let holes = out.lines().filter(|l| l.starts_with("{\"hole\"")).count();
    let arms = std::fs::read_to_string(&p).unwrap().matches("=> todo()").count();
    assert_eq!(holes, arms);
    assert!(holes >= missing);
    let _ = std::fs::remove_dir_all(p.parent().unwrap());
}
