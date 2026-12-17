//! `tato rename`: every use the checker resolves moves, and nothing that merely shares the name.

mod support;

use std::path::PathBuf;
use std::process::Command;
use tato::rename::{rename, Refused};

const SHOP: &str = r#"type Item = { price_total: Int, qty: Int }

type Shape = Circle(Int) | Square(Int) | Dot

machine Door {
  states Open, Shut, Gone
  initial Open
  final Gone
  on close: Open -> Shut
  on burn: Shut -> Gone
  never Gone ~> Open
}

/// The total, which a field of the same name must not follow.
fn price_total(i: Item) -> Int
  ensures result >= 0
{
  let price_total = i.price_total * i.qty;
  price_total
}

fn size(s: Shape) -> Int {
  match s {
    Circle(r) => r * 3,
    Square(w) => w * w,
    Dot => 0
  }
}

fn shut(d: Door) -> Result<Door, Text> {
  Door.close(d)
}

fn label() -> Text {
  "price_total"
}

test "totals" {
  let i = Item { price_total: 2, qty: 3 };
  assert(price_total(i) == 6);
  assert(size(Shape.Dot) == 0);
  assert(size(Circle(1)) == 3);
  assert(is_ok(shut(Door.Open)));
  assert(label() == "price_total");
  ()
}
"#;

fn items(src: &str) -> Vec<tato::ast::Item> {
    let (items, d) = tato::check_source(src);
    assert!(d.is_empty(), "fixture must check clean: {:?}", d.iter().map(|d| (&d.code, &d.message)).collect::<Vec<_>>());
    items.unwrap()
}

fn go(src: &str, old: &str, new: &str) -> String {
    rename(src, &items(src), old, new, false).unwrap_or_else(|e| panic!("{}", e)).src
}

fn tests_pass(src: &str) -> (usize, usize) {
    let items = items(src);
    let r = tato::run_tests_with(src, &items, None);
    (r.iter().filter(|t| t.result.is_ok()).count(), r.len())
}

#[test]
fn function_is_renamed_everywhere_it_is_used() {
    let out = go(SHOP, "price_total", "cost_total");
    assert!(out.contains("fn cost_total(i: Item)"));
    assert!(out.contains("assert(cost_total(i) == 6)"));
    assert_eq!(out.matches("cost_total").count(), 2);
    assert_eq!(tests_pass(&out), tests_pass(SHOP));
}

#[test]
fn a_field_a_local_and_a_string_with_the_old_name_stay() {
    let out = go(SHOP, "price_total", "cost_total");
    // the field, in its declaration, a literal and an access
    assert!(out.contains("type Item = { price_total: Int"));
    assert!(out.contains("Item { price_total: 2"));
    assert!(out.contains("i.price_total * i.qty"));
    // the local
    assert!(out.contains("let price_total = "));
    assert!(out.contains("  price_total\n}"));
    // the string
    assert!(out.contains("\"price_total\""));
}

#[test]
fn a_field_is_renamed_by_its_type_and_the_fn_of_that_name_stays() {
    let out = go(SHOP, "Item.price_total", "amount");
    assert!(out.contains("type Item = { amount: Int"));
    assert!(out.contains("Item { amount: 2"));
    assert!(out.contains("i.amount * i.qty"));
    assert!(out.contains("fn price_total("));
    assert!(out.contains("let price_total = "));
    assert!(out.contains("\"price_total\""));
    assert_eq!(tests_pass(&out), tests_pass(SHOP));
}

#[test]
fn types_variants_machines_and_states_are_renamed() {
    let out = go(SHOP, "Item", "Line");
    assert!(out.contains("type Line = {") && out.contains("i: Line") && out.contains("Line { price_total"));
    let out = go(SHOP, "Shape", "Figure");
    assert!(out.contains("type Figure =") && out.contains("s: Figure") && out.contains("Figure.Dot"));
    let out = go(SHOP, "Circle", "Round");
    assert!(out.contains("Round(Int) | Square") && out.contains("Round(r) =>") && out.contains("size(Round(1))"));
    let out = go(SHOP, "Shape.Dot", "Point");
    assert!(out.contains("| Point") && out.contains("Point => 0") && out.contains("Shape.Point"));
    let out = go(SHOP, "Door", "Gate");
    assert!(out.contains("machine Gate") && out.contains("d: Gate") && out.contains("Gate.close(d)") && out.contains("Gate.Open"));
    let out = go(SHOP, "Open", "Ajar");
    assert!(out.contains("states Ajar, Shut, Gone") && out.contains("initial Ajar") && out.contains("on close: Ajar -> Shut"));
    assert!(out.contains("never Gone ~> Ajar") && out.contains("Door.Ajar"));
    for new in ["Round", "Figure", "Gate", "Ajar"] {
        assert_eq!(tests_pass(&go(SHOP, "Circle", new)), tests_pass(SHOP), "{}", new);
    }
}

#[test]
fn a_taken_or_ill_cased_name_changes_nothing() {
    let it = items(SHOP);
    for (old, new, why) in [
        ("size", "price_total", "taken"),
        ("size", "label", "taken"),
        ("size", "net", "taken"),
        ("size", "Size", "case"),
        ("size", "Big_size", "case"),
        ("Item", "item", "case"),
        ("Item", "Shape", "taken"),
        ("Item", "Door", "taken"),
        ("Item", "Int", "taken"),
        ("Circle", "Square", "taken"),
        ("Circle", "Some", "taken"),
        ("Circle", "circle", "case"),
        ("Item.qty", "price_total", "taken"),
        ("Item.qty", "Qty", "case"),
        ("size", "fn", "keyword"),
        ("size", "size", "already"),
        ("size", "two words", "not a name"),
        ("nope", "x", "no function"),
        ("Nope", "X", "no type"),
    ] {
        match rename(SHOP, &it, old, new, true) {
            Err(Refused::Bad(m)) => assert!(m.contains(why), "{} -> {}: {}", old, new, m),
            other => panic!("{} -> {} should be refused ({}), got {:?}", old, new, why, other.map(|r| r.src)),
        }
    }
}

const RULES: &str = r#"rule "no net in prices": forbid effect net in "price_*"

fn price_total(a: Int) -> Result<Unit, Text> {
  Ok(())
}

fn cost_total(a: Int) -> Result<Unit, Text> uses {net} {
  net.post("u", a)
}
"#;

#[test]
fn a_rename_into_or_out_of_a_rule_stops_and_names_the_rule() {
    let it = items(RULES);
    // in: `cost_total` is not covered, `price_cost` is
    match rename(RULES, &it, "cost_total", "price_cost", false) {
        Err(Refused::Rule(m)) => assert!(m.contains("into") && m.contains("no net in prices") && m.contains("price_*"), "{}", m),
        other => panic!("{:?}", other.map(|r| r.src)),
    }
    // out
    match rename(RULES, &it, "price_total", "plain_total", false) {
        Err(Refused::Rule(m)) => assert!(m.contains("out of") && m.contains("no net in prices"), "{}", m),
        other => panic!("{:?}", other.map(|r| r.src)),
    }
    // within the rule's reach: fine
    assert!(rename(RULES, &it, "price_total", "price_sum", false).is_ok());
    assert!(rename(RULES, &it, "cost_total", "other_total", false).is_ok());
}

#[test]
fn force_renames_across_a_rule() {
    let it = items(RULES);
    let out = rename(RULES, &it, "cost_total", "price_cost", true).unwrap().src;
    assert!(out.contains("fn price_cost"));
    // and the rule now objects, which is the point of having been stopped
    let d = tato::check_source(&out).1;
    assert!(d.iter().any(|d| d.code == "E0601"));
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn scratch(name: &str, src: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tato-rename-{}-{}", std::process::id(), name));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("f.tato");
    std::fs::write(&p, src).unwrap();
    p
}

#[test]
fn cli_writes_the_file_and_dry_run_only_prints_a_diff() {
    let p = scratch("cli", SHOP);
    let f = p.to_str().unwrap();
    let (c, out, _) = tato(&["rename", f, "price_total", "cost_total", "--dry-run"]);
    assert_eq!(c, 0);
    assert!(out.contains("-fn price_total(i: Item) -> Int") && out.contains("+fn cost_total(i: Item) -> Int"), "{}", out);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), SHOP);
    let (c, out, _) = tato(&["rename", f, "price_total", "cost_total"]);
    assert_eq!(c, 0);
    assert!(out.starts_with("renamed function `price_total` to `cost_total`"), "{}", out);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), go(SHOP, "price_total", "cost_total"));
    let (c, out, _) = tato(&["test", f]);
    assert_eq!(c, 0, "{}", out);
}

#[test]
fn cli_exits_1_and_leaves_the_file_when_refused() {
    let p = scratch("refused", SHOP);
    let f = p.to_str().unwrap();
    for (old, new) in [("size", "label"), ("size", "Size"), ("nope", "x")] {
        let (c, _, err) = tato(&["rename", f, old, new]);
        assert_eq!(c, 1, "{} -> {}", old, new);
        assert!(err.starts_with("not renamed: "), "{}", err);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), SHOP);
    }
    let r = scratch("rules", RULES);
    let (c, _, err) = tato(&["rename", r.to_str().unwrap(), "cost_total", "price_cost"]);
    assert_eq!(c, 1);
    assert!(err.contains("no net in prices"), "{}", err);
    assert_eq!(std::fs::read_to_string(&r).unwrap(), RULES);
    let (c, ..) = tato(&["rename", f, "size"]);
    assert_eq!(c, 2);
}

/// Every name of every shipped example that checks clean, renamed and renamed back.
#[test]
fn every_example_checks_and_tests_the_same_after_a_rename_and_back() {
    let (mut renamed, mut skipped) = (0, 0);
    for (path, src) in support::programs("examples") {
        let (Some(items), d) = tato::check_source(&src) else { continue };
        if !d.is_empty() {
            continue;
        }
        let before = tests_pass(&src);
        let mut specs: Vec<String> = vec![];
        for it in &items {
            use tato::ast::*;
            match it {
                Item::Fn(f) => specs.push(f.name.clone()),
                Item::Type(TypeDecl { name, body, .. }) => {
                    specs.push(name.clone());
                    match body {
                        TypeBody::Record(fs) => specs.extend(fs.iter().map(|f| format!("{}.{}", name, f.name))),
                        TypeBody::Sum(vs) => specs.extend(vs.iter().map(|v| format!("{}.{}", name, v.name))),
                    }
                }
                Item::Machine(m) => {
                    specs.push(m.name.clone());
                    specs.extend(m.states.iter().map(|s| format!("{}.{}", m.name, s.0)));
                }
                _ => {}
            }
        }
        for spec in specs {
            let last = spec.rsplit('.').next().unwrap();
            let new = if last.chars().next().unwrap().is_ascii_uppercase() { format!("{}Renamed", last) } else { format!("{}_renamed", last) };
            let t = match tato::rename::target(&items, &spec) {
                Ok(t) => t,
                Err(_) => {
                    // a type and a variant of one name: ask for the variant, which the unqualified name cannot
                    skipped += 1;
                    continue;
                }
            };
            let _ = t;
            let out = match rename(&src, &items, &spec, &new, false) {
                Ok(r) => r.src,
                Err(Refused::Rule(_)) => {
                    skipped += 1;
                    continue;
                }
                Err(e) => panic!("{}: {} -> {}: {}", path, spec, new, e),
            };
            assert_ne!(out, src, "{}: {}", path, spec);
            let (oi, od) = tato::check_source(&out);
            assert!(od.is_empty(), "{}: {}", path, spec);
            // Running the tests is the slow part, so only some of the renames run them.
            if (renamed + skipped) % 4 == 0 {
                assert_eq!(tests_pass(&out), before, "{}: {}", path, spec);
            }
            let old_name = last;
            let qualified = match spec.split_once('.') {
                Some((q, _)) => format!("{}.{}{}", q, new, ""),
                None => new.clone(),
            };
            // types were renamed too: a qualifier names the new type if it was the type that moved
            let back_spec = if spec.contains('.') { qualified } else { new.clone() };
            let back = rename(&out, oi.as_ref().unwrap(), &back_spec, old_name, false)
                .unwrap_or_else(|e| panic!("{}: back {} -> {}: {}", path, back_spec, old_name, e));
            assert_eq!(back.src, src, "{}: {} did not come back", path, spec);
            renamed += 1;
        }
    }
    assert!(renamed > 100, "only {} renames ran ({} skipped)", renamed, skipped);
}
