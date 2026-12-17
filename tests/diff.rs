//! `tato diff`: what changed in meaning, and what got looser.

use std::path::PathBuf;
use std::process::Command;
use tato::diff::{diff, Diff, Kind};

const BASE: &str = r#"
type Money = { cents: Int }

machine Order {
  states Draft, Paid, Shipped, Cancelled
  initial Draft
  final Shipped, Cancelled
  on pay: Draft -> Paid
  on ship: Paid -> Shipped
  on cancel: Draft -> Cancelled
  never Cancelled ~> Shipped
}

rule "pricing stays pure": forbid effect net in "price_*"

fn price(m: Money, qty: Int) -> Money
  requires qty > 0
  ensures result.cents >= m.cents
{ Money { cents: m.cents * qty } }

fn charge(m: Money) -> Result<Unit, Text> uses {net} { net.post("https://pay.example", m.cents) }

fn checkout(m: Money) -> Result<Unit, Text> uses {net} {
  charge(price(m, 2))
}

test "price" { assert(price(Money { cents: 1 }, 2) == Money { cents: 2 }) }
"#;

fn run(old: &str, new: &str) -> Diff {
    for s in [old, new] {
        let (_, d) = tato::check_source(s);
        assert!(d.is_empty(), "fixture must check clean: {:?}\n{}", d.iter().map(|d| &d.message).collect::<Vec<_>>(), s);
    }
    diff(&tato::check_source(old).0.unwrap(), &tato::check_source(new).0.unwrap())
}

fn whats(d: &Diff, k: Kind) -> Vec<String> {
    d.items.iter().flat_map(|i| i.changes.iter().filter(|c| c.kind == k).map(move |c| format!("{}: {}", i.item, c.what))).collect()
}

#[test]
fn layout_order_and_docs_give_an_empty_diff() {
    let messy = r#"
/// A doc that was not there before.
test "price" {
    assert(price(Money{cents:1},2)==Money{cents:2})
}

fn checkout(m: Money) -> Result<Unit, Text> uses {net} {
        charge( price( m,   2 ) )
}
fn charge(m: Money) -> Result<Unit, Text> uses { net } { net.post("https://pay.example",
    m.cents) }

/// Now documented.
fn price(m: Money, qty: Int) -> Money
    ensures result.cents >= m.cents
    requires qty > 0
{ Money { cents: m.cents * qty } }

rule "pricing stays pure": forbid effect net in "price_*"

machine Order {
  states Cancelled, Shipped, Paid, Draft
  initial Draft
  final Cancelled, Shipped
  on cancel: Draft -> Cancelled
  on ship: Paid -> Shipped
  on pay: Draft -> Paid
  never Cancelled ~> Shipped
}

type Money = {
  cents: Int
}
"#;
    let d = run(BASE, messy);
    assert!(d.is_empty(), "{}", d.render());
    assert_eq!(d.render(), "no changes in meaning\n");
}

#[test]
fn removed_contract_is_looser() {
    let new = BASE.replace("  requires qty > 0\n", "");
    let d = run(BASE, &new);
    assert_eq!(whats(&d, Kind::Looser), ["fn price: requires removed: `(qty > 0)`"]);
    let new = BASE.replace("  ensures result.cents >= m.cents\n", "");
    assert_eq!(whats(&run(BASE, &new), Kind::Looser), ["fn price: ensures removed: `(result.cents >= m.cents)`"]);
}

#[test]
fn removed_never_is_looser() {
    let new = BASE.replace("  never Cancelled ~> Shipped\n", "");
    assert_eq!(whats(&run(BASE, &new), Kind::Looser), ["machine Order: removed: never Cancelled ~> Shipped"]);
}

#[test]
fn removed_rule_is_looser() {
    let new = BASE.replace("rule \"pricing stays pure\": forbid effect net in \"price_*\"\n", "");
    assert_eq!(whats(&run(BASE, &new), Kind::Looser), ["rule \"pricing stays pure\": removed"]);
}

#[test]
fn removed_test_is_looser() {
    let new = BASE.replace("test \"price\" { assert(price(Money { cents: 1 }, 2) == Money { cents: 2 }) }\n", "");
    assert_eq!(whats(&run(BASE, &new), Kind::Looser), ["test \"price\": removed"]);
}

#[test]
fn added_effect_is_looser() {
    let new = BASE.replace("fn price(m: Money, qty: Int) -> Money\n", "fn price(m: Money, qty: Int) -> Money uses {io}\n");
    let new = new.replace("fn checkout(m: Money) -> Result<Unit, Text> uses {net}", "fn checkout(m: Money) -> Result<Unit, Text> uses {net, io}");
    let new = new.replace("{ Money { cents: m.cents * qty } }", "{ io.print(\"x\"); Money { cents: m.cents * qty } }");
    let d = run(BASE, &new);
    assert_eq!(whats(&d, Kind::Looser), ["fn checkout: effect added: io", "fn price: effect added: io"]);
}

#[test]
fn added_transition_is_looser() {
    let new = BASE.replace("  on cancel: Draft -> Cancelled\n", "  on cancel: Draft -> Cancelled\n  on cancel: Paid -> Cancelled\n");
    assert_eq!(whats(&run(BASE, &new), Kind::Looser), ["machine Order: transition added: on cancel: Paid -> Cancelled"]);
}

#[test]
fn the_opposite_edits_are_tighter() {
    let old = BASE.replace("  requires qty > 0\n", "");
    let d = run(&old, BASE);
    assert_eq!(whats(&d, Kind::Tighter), ["fn price: requires added: `(qty > 0)`"]);
    assert!(whats(&d, Kind::Looser).is_empty());
    let old = BASE.replace("  on cancel: Draft -> Cancelled\n", "  on cancel: Draft -> Cancelled\n  on cancel: Paid -> Cancelled\n");
    let d = run(&old, BASE);
    assert_eq!(whats(&d, Kind::Tighter), ["machine Order: transition removed: on cancel: Paid -> Cancelled"]);
    let new = BASE.replace(" uses {net} { net.post(\"https://pay.example\", m.cents) }", " { Ok(()) }");
    assert_eq!(whats(&run(BASE, &new), Kind::Tighter), ["fn charge: effect removed: net"]);
}

#[test]
fn an_edited_condition_is_changed_not_looser() {
    let new = BASE.replace("requires qty > 0", "requires qty > 1");
    let d = run(BASE, &new);
    assert_eq!(whats(&d, Kind::Changed), ["fn price: requires edited: `(qty > 0)` -> `(qty > 1)`"]);
    assert!(whats(&d, Kind::Looser).is_empty() && whats(&d, Kind::Tighter).is_empty());
}

#[test]
fn bodies_signatures_types_and_globs_are_changed() {
    let new = BASE.replace("m.cents * qty", "m.cents * qty * 1");
    assert_eq!(whats(&run(BASE, &new), Kind::Changed), ["fn price: body"]);
    let new = BASE.replace("forbid effect net in \"price_*\"", "forbid effect net in \"pri*\"");
    assert_eq!(whats(&run(BASE, &new), Kind::Changed).len(), 1);
    let new = BASE.replace("test \"price\" { assert(price(Money { cents: 1 }, 2) == Money { cents: 2 }) }", "test \"price\" { assert(true) }");
    assert_eq!(whats(&run(BASE, &new), Kind::Changed), ["test \"price\": body"]);
    let new = BASE.replace("type Money = { cents: Int }", "type Money = { cents: Int }\ntype Extra = { n: Int }");
    assert_eq!(whats(&run(BASE, &new), Kind::Changed), ["type Extra: added"]);
}

#[test]
fn changed_functions_list_callers_direct_and_indirect() {
    let top = format!("{}\nfn top(m: Money) -> Result<Unit, Text> uses {{net}} {{ checkout(m) }}\n", BASE);
    let new = top.replace("m.cents * qty", "m.cents * qty * 1");
    let d = run(&top, &new);
    let price = d.items.iter().find(|i| i.item == "fn price").unwrap();
    let (direct, indirect) = price.callers.clone().unwrap();
    assert_eq!(direct, ["checkout", "test \"price\""]);
    assert_eq!(indirect, ["top"]);
    // Tests count as callers, and the text and JSON both show them.
    let new = top.replace("m.cents * qty", "m.cents * qty + 0");
    let d = run(&top, &new);
    assert!(d.render().contains("callers checkout, test \"price\" (direct); top (indirect)"), "{}", d.render());
    let j = d.to_json();
    assert_eq!(j["items"][0]["callers"]["direct"], serde_json::json!(["checkout", "test \"price\""]));
}

fn tato_cmd(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR"))).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn write(name: &str, a: &str, b: &str) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("tato-diff-{}-{}", std::process::id(), name));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("old.tato"), a).unwrap();
    std::fs::write(dir.join("new.tato"), b).unwrap();
    (dir.join("old.tato").to_string_lossy().into(), dir.join("new.tato").to_string_lossy().into())
}

#[test]
fn cli_json_and_deny_looser() {
    let loose = BASE.replace("  requires qty > 0\n", "");
    let (o, n) = write("loose", BASE, &loose);
    let (c, out, _) = tato_cmd(&["diff", &o, &n]);
    assert_eq!(c, 0, "without --deny the diff only reports");
    assert!(out.contains("looser  requires removed"), "{}", out);
    let (c, out, _) = tato_cmd(&["diff", &o, &n, "--json", "--deny", "looser"]);
    assert_eq!(c, 1);
    let j: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(j["summary"]["looser"], 1);
    assert_eq!(j["items"][0]["item"], "fn price");
    let (c, _, _) = tato_cmd(&["diff", &o, &n, "--deny=looser"]);
    assert_eq!(c, 1);
    // Going the other way tightens, so the gate stays open.
    let (c, out, _) = tato_cmd(&["diff", &n, &o, "--deny", "looser"]);
    assert_eq!(c, 0);
    assert!(out.contains("tighter"));
    let (c, out, _) = tato_cmd(&["diff", &o, &o, "--deny", "looser"]);
    assert_eq!((c, out.as_str()), (0, "no changes in meaning\n"));
}

#[test]
fn cli_usage_and_bad_input() {
    let (o, n) = write("usage", BASE, BASE);
    assert_eq!(tato_cmd(&["diff", &o]).0, 2);
    assert_eq!(tato_cmd(&["diff", &o, &n, "--deny", "tighter"]).0, 2);
    assert_eq!(tato_cmd(&["diff", &o, "/nonexistent.tato"]).0, 2);
    let (o, n) = write("broken", BASE, "fn x( {");
    assert_eq!(tato_cmd(&["diff", &o, &n]).0, 1);
}
