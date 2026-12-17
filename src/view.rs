//! `tato view`: the human view. Signatures, effects, contracts, rules and machines; no bodies.

use crate::ast::*;

fn src_of<'a>(src: &'a str, e: &Expr) -> &'a str {
    &src[e.span.start..e.span.end]
}

fn docs(out: &mut String, doc: &[String]) {
    for d in doc {
        out.push_str(&format!("/// {}\n", d));
    }
}

pub fn mermaid(m: &Machine) -> String {
    let mut out = String::from("stateDiagram-v2\n");
    out.push_str(&format!("  [*] --> {}\n", m.initial.0));
    for t in &m.trans {
        out.push_str(&format!("  {} --> {}: {}\n", t.from.0, t.to.0, t.event));
    }
    for f in &m.finals {
        out.push_str(&format!("  {} --> [*]\n", f.0));
    }
    out
}

fn contains_machine(ty: &TypeExpr, items: &[Item], seen: &mut Vec<String>) -> bool {
    if ty.args.iter().any(|arg| contains_machine(arg, items, seen)) {
        return true;
    }
    if seen.contains(&ty.name) {
        return false;
    }
    seen.push(ty.name.clone());
    items.iter().any(|item| match item {
        Item::Machine(m) => m.name == ty.name,
        Item::Type(t) if t.name == ty.name => match &t.body {
            TypeBody::Record(fields) => fields.iter().any(|p| contains_machine(&p.ty, items, seen)),
            TypeBody::Sum(variants) => variants.iter().any(|v| v.fields.iter().any(|t| contains_machine(t, items, seen))),
        },
        _ => false,
    })
}

pub fn render(src: &str, items: &[Item], with_mermaid: bool) -> String {
    let mut out = String::new();
    let mut tests = vec![];
    for it in items {
        match it {
            Item::Type(t) => {
                docs(&mut out, &t.doc);
                match &t.body {
                    TypeBody::Record(fs) => {
                        let f: Vec<String> = fs.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect();
                        out.push_str(&format!("type {} = {{ {} }}\n\n", t.name, f.join(", ")));
                    }
                    TypeBody::Sum(vs) => {
                        let v: Vec<String> = vs
                            .iter()
                            .map(|v| {
                                if v.fields.is_empty() {
                                    v.name.clone()
                                } else {
                                    let f: Vec<String> = v.fields.iter().map(|t| t.to_string()).collect();
                                    format!("{}({})", v.name, f.join(", "))
                                }
                            })
                            .collect();
                        out.push_str(&format!("type {} = {}\n\n", t.name, v.join(" | ")));
                    }
                }
            }
            Item::Fn(f) => {
                docs(&mut out, &f.doc);
                let ps: Vec<String> = f.params.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect();
                let uses = if f.declared_effects().is_empty() { "pure".to_string() } else { format!("uses {{{}}}", f.declared_effects().join(", ")) };
                out.push_str(&format!("{} {}({}) -> {}  [{}]\n", if f.tool { "tool" } else { "fn" }, f.name, ps.join(", "), f.ret, uses));
                if f.tool && f.params.iter().any(|p| contains_machine(&p.ty, items, &mut vec![])) {
                    out.push_str("  accepts machine state from tool input\n");
                }
                for r in &f.requires {
                    out.push_str(&format!("  requires {}\n", src_of(src, r)));
                }
                for e in &f.ensures {
                    out.push_str(&format!("  ensures {}\n", src_of(src, e)));
                }
                out.push('\n');
            }
            Item::Rule(r) => {
                docs(&mut out, &r.doc);
                out.push_str(&format!("rule \"{}\": forbid effect {} in \"{}\"\n\n", r.name, r.effect.0, r.glob));
            }
            Item::Machine(m) => {
                docs(&mut out, &m.doc);
                let names = |v: &[(String, crate::diag::Span)]| v.iter().map(|s| s.0.clone()).collect::<Vec<_>>().join(", ");
                out.push_str(&format!("machine {}\n  states  {}\n  initial {}\n  final   {}\n", m.name, names(&m.states), m.initial.0, names(&m.finals)));
                for t in &m.trans {
                    out.push_str(&format!("  on {}: {} -> {}\n", t.event, t.from.0, t.to.0));
                }
                for n in &m.nevers {
                    out.push_str(&format!("  never {} ~> {}\n", n.from.0, n.to.0));
                }
                let events: Vec<String> = {
                    let mut e: Vec<String> = m.trans.iter().map(|t| t.event.clone()).collect();
                    e.dedup();
                    let mut seen = vec![];
                    e.retain(|x| {
                        if seen.contains(x) {
                            false
                        } else {
                            seen.push(x.clone());
                            true
                        }
                    });
                    e
                };
                for ev in events {
                    out.push_str(&format!("  fn {}.{}(s: {}) -> Result<{}, Text>  [pure]\n", m.name, ev, m.name, m.name));
                }
                if with_mermaid {
                    out.push_str("```mermaid\n");
                    out.push_str(&mermaid(m));
                    out.push_str("```\n");
                }
                out.push('\n');
            }
            Item::Test(t) => tests.push(t.name.clone()),
        }
    }
    if !tests.is_empty() {
        out.push_str("tests\n");
        for t in tests {
            out.push_str(&format!("  test \"{}\"\n", t));
        }
    }
    out
}
