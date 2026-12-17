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

fn item_hash(path: &std::path::Path, item: &str) -> String {
    let (c, out, _) = tato(&["edit", path.to_str().unwrap(), item]);
    assert_eq!(c, 0);
    serde_json::from_str::<serde_json::Value>(&out).unwrap()["hash"].as_str().unwrap().to_string()
}

fn edit_with(path: &std::path::Path, item: &str, hash: &str, text: &str, extra: &[&str]) -> (i32, serde_json::Value) {
    let w = path.with_file_name(format!("with-{}-{}.tato", item, std::process::id()));
    std::fs::write(&w, text).unwrap();
    let mut a = vec!["edit", path.to_str().unwrap(), item, "--expect", hash, "--with", w.to_str().unwrap()];
    a.extend_from_slice(extra);
    let (c, out, _) = tato(&a);
    (c, serde_json::from_str(&out).unwrap_or_else(|_| panic!("not json: {}", out)))
}

const NEW_PRICE: &str =
    "/// Total price for a line item.\nfn price_total(unit: Money, qty: Int) -> Money\n  requires qty > 0\n{ Money { cents: unit.cents * qty + 1 } }";

#[test]
fn edit_replaces_one_item_and_leaves_every_other_byte() {
    let p = tmp_copy("examples/shop.tato", "edit-ok");
    let before = std::fs::read_to_string(&p).unwrap();
    let h = item_hash(&p, "price_total");
    let (c, r) = edit_with(&p, "price_total", &h, NEW_PRICE, &[]);
    assert_eq!(c, 0, "{}", r);
    assert_eq!(r["ok"], true);
    let after = std::fs::read_to_string(&p).unwrap();
    let old = before.find("/// Total price").unwrap();
    let end = before.find("fn charge").unwrap() - 2;
    assert_eq!(after, format!("{}{}{}", &before[..old], NEW_PRICE, &before[end..]));
    // The reply's hash is the one the file now has.
    assert_eq!(r["hash"], item_hash(&p, "price_total").as_str());
}

#[test]
fn a_stale_hash_changes_nothing_and_returns_the_current_item() {
    let p = tmp_copy("examples/shop.tato", "edit-stale");
    let h = item_hash(&p, "price_total");
    assert_eq!(edit_with(&p, "price_total", &h, NEW_PRICE, &[]).0, 0);
    let moved = std::fs::read_to_string(&p).unwrap();
    let (c, r) = edit_with(&p, "price_total", &h, "fn price_total(unit: Money, qty: Int) -> Money { unit }", &[]);
    assert_eq!(c, 1);
    assert_eq!(r["error"], "stale");
    assert_eq!(r["hash"], item_hash(&p, "price_total").as_str());
    assert_eq!(r["text"], NEW_PRICE);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), moved);
}

#[test]
fn an_edit_that_breaks_a_caller_is_refused_and_dry_run_lists_it() {
    let p = tmp_copy("examples/shop.tato", "edit-breaks");
    let before = std::fs::read_to_string(&p).unwrap();
    let h = item_hash(&p, "charge");
    let bad = "fn charge(amount: Money) -> Int { 1 }";
    let (c, r) = edit_with(&p, "charge", &h, bad, &["--dry-run"]);
    assert_eq!(c, 1);
    assert_eq!(r["would_break"], serde_json::json!(["checkout"]));
    assert_eq!(std::fs::read_to_string(&p).unwrap(), before);
    let (c, r) = edit_with(&p, "charge", &h, bad, &[]);
    assert_eq!((c, r["error"].as_str()), (1, Some("breaks")));
    assert_eq!(std::fs::read_to_string(&p).unwrap(), before);
    // A dry run of a good edit says so, and still writes nothing.
    let (c, r) = edit_with(&p, "price_total", &item_hash(&p, "price_total"), NEW_PRICE, &["--dry-run"]);
    assert_eq!((c, r["would_break"].as_array().unwrap().len()), (0, 0));
    assert_eq!(std::fs::read_to_string(&p).unwrap(), before);
}

#[test]
fn of_two_racing_edits_of_one_function_one_wins_and_of_two_functions_both() {
    let p = tmp_copy("examples/shop.tato", "edit-race");
    let h = item_hash(&p, "price_total");
    let go = |n: usize| {
        let p = p.clone();
        let h = h.clone();
        std::thread::spawn(move || edit_with(&p, "price_total", &h, &NEW_PRICE.replace("+ 1", &format!("+ {}", n + 1)), &[]).0)
    };
    let codes: Vec<i32> = (0..6).map(go).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).collect();
    assert_eq!(codes.iter().filter(|c| **c == 0).count(), 1, "{:?}", codes);
    assert_eq!(codes.iter().filter(|c| **c == 1).count(), 5, "{:?}", codes);

    let p = tmp_copy("examples/shop.tato", "edit-race2");
    let (ha, hb) = (item_hash(&p, "price_total"), item_hash(&p, "charge"));
    let (pa, pb) = (p.clone(), p.clone());
    let a = std::thread::spawn(move || edit_with(&pa, "price_total", &ha, NEW_PRICE, &[]).0);
    let b = std::thread::spawn(move || {
        edit_with(
            &pb,
            "charge",
            &hb,
            "fn charge(amount: Money) -> Result<Unit, Text> uses {net} {\n  net.post(\"https://pay.example/v2\", amount.cents)\n}",
            &[],
        )
        .0
    });
    assert_eq!((a.join().unwrap(), b.join().unwrap()), (0, 0));
    let s = std::fs::read_to_string(&p).unwrap();
    assert!(s.contains("+ 1") && s.contains("pay.example/v2"));
}
