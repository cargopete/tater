//! `tato show`: the SVG and Mermaid diagrams, through the binary.

use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn temp(name: &str, contents: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("tato-show-{}-{}", std::process::id(), name));
    std::fs::write(&p, contents).unwrap();
    p
}

/// The text content of the `<g>` with this id, one string per `<text>`.
fn group(doc: &roxmltree::Document, id: &str) -> String {
    let g = doc.descendants().find(|n| n.attribute("id") == Some(id)).unwrap_or_else(|| panic!("no element `{}`", id));
    let texts: Vec<String> =
        g.descendants().filter(|n| n.has_tag_name("text")).map(|t| t.descendants().filter(|n| n.is_text()).map(|n| n.text().unwrap()).collect()).collect();
    texts.join("\n")
}

const ORDERS: &str = "examples/tools/orders.tato";

#[test]
fn svg_is_the_default_and_is_valid_xml() {
    let (c, out, err) = tato(&["show", ORDERS]);
    assert_eq!(c, 0, "{}", err);
    assert_eq!(tato(&["show", ORDERS, "--format", "svg"]).1, out);
    let doc = roxmltree::Document::parse(&out).unwrap();
    let svg = doc.root_element();
    assert!(svg.has_tag_name(("http://www.w3.org/2000/svg", "svg")));
    assert!(svg.attribute("viewBox").is_some());
    assert!(!out.contains("href"), "self-contained: nothing to fetch");
}

#[test]
fn readme_diagram_is_current() {
    let out = tato(&["show", ORDERS]).1;
    let snap = root().join("docs/show/orders.svg");
    if std::env::var("UPDATE_GOLDEN").is_ok() {
        std::fs::write(&snap, &out).unwrap();
    }
    assert_eq!(out, std::fs::read_to_string(snap).unwrap());
}

#[test]
fn svg_shows_tools_with_typed_signatures() {
    let out = tato(&["show", ORDERS]).1;
    let doc = roxmltree::Document::parse(&out).unwrap();
    let t = group(&doc, "fn-lookup_order");
    assert!(t.contains("TOOL") && t.contains("id: Int") && t.contains("Result<Order, Text>"), "{}", t);
    let t = group(&doc, "fn-quote_refund");
    for want in ["order: Order", "lines: List<Line>", "unit_cents: Int", "Result<Refund, Refusal>"] {
        assert!(t.contains(want), "{} not in\n{}", want, t);
    }
    let t = group(&doc, "fn-add_note");
    assert!(t.contains("order_id: Int") && t.contains("note: Text") && t.contains("Result<Unit, Text>"), "{}", t);
    assert!(!out.contains("fn-total_qty"), "a helper with no contracts is not an entry");
}

#[test]
fn svg_draws_an_edge_only_for_a_declared_effect() {
    let out = tato(&["show", ORDERS]).1;
    let doc = roxmltree::Document::parse(&out).unwrap();
    let edges: Vec<&str> = doc.descendants().filter_map(|n| n.attribute("data-edge")).collect();
    assert_eq!(edges, ["add_note:net"]);
    assert!(group(&doc, "fn-add_note").contains("uses {net}"));
    assert!(group(&doc, "fn-lookup_order").contains("pure"));
    assert!(group(&doc, "effect-io").contains("not reachable"));
}

#[test]
fn svg_separates_what_is_proven_from_what_is_checked_at_runtime() {
    let out = tato(&["show", ORDERS]).1;
    let doc = roxmltree::Document::parse(&out).unwrap();
    for (id, clause) in
        [("fn-lookup_order", "requires id > 0"), ("fn-quote_refund", "requires unit_cents >= 0"), ("fn-add_note", "requires text.len(note) > 0")]
    {
        let t = group(&doc, id);
        assert!(t.contains(clause) && t.contains("CHECKED AT RUNTIME") && !t.contains("PROVEN"), "{}", t);
    }
    let t = group(&doc, "proven");
    assert!(t.contains("PROVEN") && t.contains("never Returned ~> Shipped") && t.contains("Shipment"), "{}", t);
}

#[test]
fn mermaid_has_tools_effects_and_checked_rules() {
    let (c, out, err) = tato(&["show", ORDERS, "--format", "mermaid"]);
    assert_eq!(c, 0, "{}", err);
    assert_eq!(out.lines().next(), Some("flowchart LR"));
    for want in [
        "tool lookup_order",
        "tool quote_refund",
        "tool add_note",
        "unit_cents: Int",
        "Result#lt;Refund, Refusal#gt;",
        "uses {net}",
        "requires id #gt; 0",
        "checked at runtime",
        "proven at check time",
        "never Returned ~#gt; Shipped",
    ] {
        assert!(out.contains(want), "{} not in\n{}", want, out);
    }
    let edges: Vec<&str> = out.lines().filter(|l| l.contains("-->")).collect();
    assert_eq!(edges, ["  fn_add_note -->|uses| effect_net"]);
}

#[test]
fn rules_and_ensures_and_main() {
    let p = temp(
        "rules.tato",
        r#"rule "pricing stays pure": forbid effect net in "price_*"
rule "nothing here": forbid effect time in "zzz_*"

fn price_of(n: Int) -> Int
  ensures result >= n
{ n }

fn main() -> Unit uses {io} { io.print(price_of(2)) }
"#,
    );
    let (c, out, err) = tato(&["show", p.to_str().unwrap()]);
    assert_eq!(c, 0, "{}", err);
    let doc = roxmltree::Document::parse(&out).unwrap();
    assert!(group(&doc, "fn-price_of").contains("ensures result >= n"));
    let t = group(&doc, "proven");
    assert!(t.contains("pricing stays pure") && t.contains("forbid effect net in \"price_*\""), "{}", t);
    assert!(t.contains("matches no functions"), "a vacuous rule must say so:\n{}", t);
    let edges: Vec<&str> = doc.descendants().filter_map(|n| n.attribute("data-edge")).collect();
    assert_eq!(edges, ["main:io"]);
    std::fs::remove_file(p).unwrap();
}

#[test]
fn markup_in_source_is_escaped() {
    let p = temp("escape.tato", "fn f(t: Text) -> Bool\n  requires t != \"</text><script>&\\\"#\"\n{ true }\n");
    let path = p.to_str().unwrap();
    let (c, out, err) = tato(&["show", path]);
    assert_eq!(c, 0, "{}", err);
    let doc = roxmltree::Document::parse(&out).unwrap();
    assert!(!doc.descendants().any(|n| n.has_tag_name("script")));
    assert!(group(&doc, "fn-f").contains("</text><script>&"));
    let (_, out, _) = tato(&["show", path, "--format=mermaid"]);
    assert!(out.contains("#lt;/text#gt;#lt;script#gt;#amp;") && !out.contains("<script>"), "{}", out);
    std::fs::remove_file(p).unwrap();
}

#[test]
fn out_writes_the_file_and_prints_nothing() {
    let p = temp("out.svg", "");
    let (c, out, err) = tato(&["show", ORDERS, "--out", p.to_str().unwrap()]);
    assert_eq!((c, out.as_str()), (0, ""), "{}", err);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), tato(&["show", ORDERS]).1);
    std::fs::remove_file(p).unwrap();
}

#[test]
fn out_will_not_overwrite_the_source() {
    let src = "fn f() -> Int { 1 }\n";
    let p = temp("self.tato", src);
    let path = p.to_str().unwrap();
    let (c, _, err) = tato(&["show", path, "--out", path]);
    assert_eq!(c, 2);
    assert!(err.contains("source file"), "{}", err);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), src);
    std::fs::remove_file(p).unwrap();
}

#[test]
fn missing_file_exits_non_zero_cleanly() {
    let (c, out, err) = tato(&["show", "no/such/file.tato"]);
    assert_eq!((c, out.as_str()), (2, ""));
    assert!(err.contains("cannot read no/such/file.tato") && !err.contains("panicked"), "{}", err);
}

#[test]
fn invalid_file_exits_non_zero_and_writes_nothing() {
    for (name, src) in [("syntax.tato", "fn ("), ("effect.tato", "fn f() -> Unit { io.print(1) }\n")] {
        let p = temp(name, src);
        let dest = p.with_extension("svg");
        let (c, out, err) = tato(&["show", p.to_str().unwrap(), "--out", dest.to_str().unwrap()]);
        assert_eq!((c, out.as_str()), (1, ""));
        assert!(err.contains("error[") && !err.contains("panicked"), "{}", err);
        assert!(!dest.exists());
        std::fs::remove_file(p).unwrap();
    }
}

#[test]
fn bad_usage_exits_2() {
    for args in [
        vec!["show"],
        vec!["show", ORDERS, "--format", "png"],
        vec!["show", ORDERS, "--format"],
        vec!["show", ORDERS, "--out"],
        vec!["show", ORDERS, "--nope"],
        vec!["show", ORDERS, ORDERS],
    ] {
        let (c, out, _) = tato(&args);
        assert_eq!((c, out.as_str()), (2, ""), "{:?}", args);
    }
}
