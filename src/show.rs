//! `tato show`: a checked program as a diagram. Tools, the effects they can reach, what is proven and
//! what is only checked at runtime. Assumes the program checked clean, or "proven" would be untrue.

use crate::ast::*;
use crate::check::{glob_match, EFFECTS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Svg,
    Mermaid,
}

pub fn render(file: &str, src: &str, items: &[Item], format: Format) -> String {
    let d = Diagram::new(src, items);
    match format {
        Format::Svg => svg(file, &d),
        Format::Mermaid => mermaid(&d),
    }
}

struct Diagram<'a> {
    /// Tools, `main`, and any other fn with effects or contracts; every fn if that leaves none.
    fns: Vec<&'a FnDecl>,
    hidden: usize,
    contracts: Vec<Vec<String>>,
    proven: Vec<String>,
}

impl<'a> Diagram<'a> {
    fn new(src: &str, items: &'a [Item]) -> Diagram<'a> {
        let all: Vec<&FnDecl> = items.iter().filter_map(|it| if let Item::Fn(f) = it { Some(f) } else { None }).collect();
        let mut fns: Vec<&FnDecl> = all
            .iter()
            .copied()
            .filter(|f| f.tool || f.name == "main" || !f.declared_effects().is_empty() || !f.requires.is_empty() || !f.ensures.is_empty())
            .collect();
        if fns.is_empty() {
            fns = all.clone();
        }
        let clause = |kw: &str, e: &Expr| {
            let text: Vec<&str> = src[e.span.start..e.span.end].lines().map(str::trim).collect();
            format!("{} {}", kw, text.join(" "))
        };
        let contracts =
            fns.iter().map(|f| f.requires.iter().map(|e| clause("requires", e)).chain(f.ensures.iter().map(|e| clause("ensures", e))).collect()).collect();
        let mut proven = vec![];
        for it in items {
            match it {
                Item::Machine(m) => {
                    for n in &m.nevers {
                        proven.push(format!("machine {}: never {} ~> {}", m.name, n.from.0, n.to.0));
                    }
                }
                Item::Rule(r) => {
                    let covers = match all.iter().filter(|f| glob_match(&r.glob, &f.name)).count() {
                        0 => "matches no functions".to_string(),
                        1 => "covers 1 function".to_string(),
                        n => format!("covers {} functions", n),
                    };
                    proven.push(format!("rule \"{}\": forbid effect {} in \"{}\" ({})", r.name, r.effect.0, r.glob, covers));
                }
                _ => {}
            }
        }
        Diagram { hidden: all.len() - fns.len(), fns, contracts, proven }
    }
}

fn kind(f: &FnDecl) -> &'static str {
    if f.tool {
        "tool"
    } else {
        "fn"
    }
}

fn effects_label(f: &FnDecl) -> String {
    let e = f.declared_effects();
    if e.is_empty() {
        "pure".to_string()
    } else {
        format!("uses {{{}}}", e.join(", "))
    }
}

fn mermaid_text(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '#' => out.push_str("#35;"),
            '"' => out.push_str("#quot;"),
            '<' => out.push_str("#lt;"),
            '>' => out.push_str("#gt;"),
            '&' => out.push_str("#amp;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn mermaid(d: &Diagram) -> String {
    let mut out = String::from("flowchart LR\n");
    for (f, contracts) in d.fns.iter().zip(&d.contracts) {
        let mut lines = vec![format!("{} {}", kind(f), f.name)];
        lines.extend(f.params.iter().map(|p| format!("{}: {}", p.name, p.ty)));
        lines.push(format!("-> {}", f.ret));
        lines.push(effects_label(f));
        if !contracts.is_empty() {
            lines.push("checked at runtime:".to_string());
            lines.extend(contracts.iter().cloned());
        }
        let label: Vec<String> = lines.iter().map(|l| mermaid_text(l)).collect();
        out.push_str(&format!("  fn_{}[\"{}\"]\n", f.name, label.join("<br/>")));
    }
    for e in EFFECTS {
        if d.fns.iter().any(|f| f.declared_effects().iter().any(|x| x == e)) {
            out.push_str(&format!("  effect_{}([\"effect: {}\"])\n", e, e));
        }
    }
    if !d.proven.is_empty() {
        let mut lines = vec!["proven at check time".to_string()];
        lines.extend(d.proven.iter().map(|l| mermaid_text(l)));
        out.push_str(&format!("  proven[[\"{}\"]]\n", lines.join("<br/>")));
    }
    for f in &d.fns {
        let mut effects = f.declared_effects();
        effects.sort();
        effects.dedup();
        for e in effects {
            out.push_str(&format!("  fn_{} -->|uses| effect_{}\n", f.name, e));
        }
    }
    out
}

const BG: &str = "#0d1017";
const CARD: &str = "#171c26";
const LINE: &str = "#343d4e";
const INK: &str = "#edf0f5";
const MUTED: &str = "#a3adbd";
const POTATO: &str = "#f2b84b";
const RUNTIME: &str = "#79b8ff";
const PROVEN: &str = "#4ade80";

fn effect_colour(e: &str) -> &'static str {
    match e {
        "io" => "#c99bff",
        "net" => "#ff7b72",
        _ => "#39d0d8",
    }
}

const FONT: &str = "ui-monospace, SFMono-Regular, Menlo, Consolas, 'DejaVu Sans Mono', monospace";
const SIZE: f64 = 14.0;
const SMALL: f64 = 11.0;
const ROW: f64 = 22.0;
const PAD: f64 = 18.0;
const MARGIN: f64 = 32.0;
const GAP: f64 = 20.0;
const GUTTER: f64 = 130.0;
const EFFECT_W: f64 = 190.0;
const EFFECT_H: f64 = 66.0;
const WRAP: usize = 58;

fn columns(s: &str) -> usize {
    s.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum()
}

/// An upper bound for the monospace fonts in `FONT`, which are all close to 0.6em.
fn width(s: &str, size: f64) -> f64 {
    columns(s) as f64 * size * 0.62
}

fn wrap(s: &str, max: usize) -> Vec<String> {
    let mut lines = vec![];
    let mut rest: Vec<char> = s.chars().collect();
    loop {
        let indent = if lines.is_empty() { "" } else { "  " };
        let (mut fit, mut used) = (0, indent.len());
        while fit < rest.len() {
            let w = if rest[fit].is_ascii() { 1 } else { 2 };
            if used + w > max {
                break;
            }
            used += w;
            fit += 1;
        }
        if fit == rest.len() {
            lines.push(format!("{}{}", indent, rest.iter().collect::<String>()));
            return lines;
        }
        let cut = rest[..=fit].iter().rposition(|c| *c == ' ').filter(|i| *i > 0).unwrap_or(fit);
        lines.push(format!("{}{}", indent, rest[..cut].iter().collect::<String>()));
        let skip = cut + usize::from(rest[cut] == ' ');
        rest.drain(..skip);
    }
}

fn xml(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // Not allowed in XML 1.0, escaped or not.
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

fn text(out: &mut String, x: f64, y: f64, size: f64, fill: &str, extra: &str, s: &str) {
    out.push_str(&format!(
        "    <text x=\"{:.1}\" y=\"{:.1}\" font-size=\"{}\" fill=\"{}\"{} xml:space=\"preserve\">{}</text>\n",
        x,
        y,
        size,
        fill,
        extra,
        xml(s)
    ));
}

fn rect(out: &mut String, [x, y, w, h]: [f64; 4], fill: &str, stroke: &str, extra: &str) {
    out.push_str(&format!(
        "    <rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" rx=\"10\" fill=\"{}\" stroke=\"{}\"{}/>\n",
        x, y, w, h, fill, stroke, extra
    ));
}

const BOLD: &str = " font-weight=\"600\"";
const LABEL: &str = " font-weight=\"600\" letter-spacing=\"1\"";

fn svg(file: &str, d: &Diagram) -> String {
    struct Card {
        params: Vec<String>,
        contracts: Vec<String>,
        y: f64,
        h: f64,
    }
    let head = 46.0;
    let top = MARGIN + 74.0;
    let mut y = top;
    let mut card_w: f64 = 400.0;
    let mut cards = vec![];
    for (f, contracts) in d.fns.iter().zip(&d.contracts) {
        let mut params: Vec<String> = f.params.iter().flat_map(|p| wrap(&format!("{}: {}", p.name, p.ty), WRAP)).collect();
        params.extend(wrap(&format!("-> {}", f.ret), WRAP));
        let contracts: Vec<String> = contracts.iter().flat_map(|c| wrap(c, WRAP)).collect();
        let title = 58.0 + width(&f.name, 16.0) + 28.0 + width(&effects_label(f), 12.0) + 20.0;
        card_w = card_w.max(title + 2.0 * PAD);
        for l in params.iter().chain(&contracts) {
            card_w = card_w.max(width(l, SIZE) + 2.0 * PAD);
        }
        let mut h = head + params.len() as f64 * ROW + 12.0;
        if !contracts.is_empty() {
            h += 34.0 + contracts.len() as f64 * ROW;
        }
        cards.push(Card { params, contracts, y, h });
        y += h + GAP;
    }
    let effects_h = EFFECTS.len() as f64 * (EFFECT_H + GAP);
    let body_bottom = y.max(top + effects_h);
    let effects_x = MARGIN + card_w + GUTTER;
    let total_w = effects_x + EFFECT_W + MARGIN;
    let effect_y = |i: usize| top + i as f64 * (EFFECT_H + GAP);

    let panel_w = total_w - 2.0 * MARGIN;
    let chars = ((panel_w - 2.0 * PAD) / (SIZE * 0.62)) as usize;
    let proven: Vec<String> = if d.proven.is_empty() {
        vec!["no `never` invariants or `rule`s in this file".to_string()]
    } else {
        d.proven.iter().flat_map(|p| wrap(p, chars)).collect()
    };
    let panel_y = body_bottom;
    let panel_h = 46.0 + proven.len() as f64 * ROW + 8.0;
    let mut total_h = panel_y + panel_h + MARGIN;
    if d.hidden > 0 {
        total_h += 24.0;
    }

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.0}\" height=\"{h:.0}\" viewBox=\"0 0 {w:.0} {h:.0}\" font-family=\"{f}\" role=\"img\">\n  <title>tato show {t}</title>\n  <rect width=\"100%\" height=\"100%\" fill=\"{bg}\"/>\n",
        w = total_w.ceil(),
        h = total_h.ceil(),
        f = FONT,
        t = xml(file),
        bg = BG
    );
    let heading: String = wrap(file, ((total_w - 2.0 * MARGIN) / (20.0 * 0.62)) as usize).swap_remove(0);
    text(&mut out, MARGIN, MARGIN + 20.0, 20.0, INK, BOLD, &heading);
    text(&mut out, MARGIN, MARGIN + 46.0, 12.0, MUTED, "", "tato show: what it exposes, what it can touch, what is checked");

    // Edges first, so that boxes sit on top of their ends.
    for (f, c) in d.fns.iter().zip(&cards) {
        let mut effects = f.declared_effects();
        effects.sort();
        effects.dedup();
        for (n, e) in effects.iter().enumerate() {
            let i = EFFECTS.iter().position(|x| x == e).expect("a checked program has known effects");
            let (x1, y1) = (MARGIN + card_w, c.y + 23.0 + n as f64 * 10.0);
            let (x2, y2) = (effects_x, effect_y(i) + EFFECT_H / 2.0);
            let mid = (x1 + x2) / 2.0;
            let colour = effect_colour(e);
            out.push_str(&format!(
                "  <g data-edge=\"{}:{}\">\n    <path d=\"M{x1:.1},{y1:.1} C{mid:.1},{y1:.1} {mid:.1},{y2:.1} {:.1},{y2:.1}\" fill=\"none\" stroke=\"{colour}\" stroke-width=\"2\"/>\n    <path d=\"M{x2:.1},{y2:.1} l-10,-5.5 v11 z\" fill=\"{colour}\"/>\n  </g>\n",
                f.name,
                e,
                x2 - 9.0
            ));
        }
    }

    for (f, c) in d.fns.iter().zip(&cards) {
        out.push_str(&format!("  <g id=\"fn-{}\">\n", f.name));
        rect(&mut out, [MARGIN, c.y, card_w, c.h], CARD, if f.tool { POTATO } else { LINE }, "");
        let x = MARGIN + PAD;
        text(&mut out, x, c.y + 29.0, SMALL, if f.tool { POTATO } else { MUTED }, LABEL, &kind(f).to_uppercase());
        text(&mut out, x + 48.0, c.y + 30.0, 16.0, INK, BOLD, &f.name);
        let label = effects_label(f);
        let pill_w = width(&label, 12.0) + 20.0;
        let pill_x = MARGIN + card_w - PAD - pill_w;
        let effects = f.declared_effects();
        let colour = effects.first().map_or(MUTED, |e| effect_colour(e));
        rect(&mut out, [pill_x, c.y + 12.0, pill_w, 24.0], BG, colour, "");
        text(&mut out, pill_x + 10.0, c.y + 28.5, 12.0, colour, "", &label);
        let mut ly = c.y + head + 15.0;
        for l in &c.params {
            text(&mut out, x, ly, SIZE, MUTED, "", l);
            ly += ROW;
        }
        if !c.contracts.is_empty() {
            out.push_str(&format!(
                "    <line x1=\"{:.1}\" x2=\"{:.1}\" y1=\"{:.1}\" y2=\"{:.1}\" stroke=\"{}\"/>\n",
                x,
                MARGIN + card_w - PAD,
                ly - 6.0,
                ly - 6.0,
                LINE
            ));
            text(&mut out, x, ly + 14.0, SMALL, RUNTIME, LABEL, "CHECKED AT RUNTIME");
            ly += 39.0;
            for l in &c.contracts {
                text(&mut out, x, ly, SIZE, INK, "", l);
                ly += ROW;
            }
        }
        out.push_str("  </g>\n");
    }

    for (i, e) in EFFECTS.iter().enumerate() {
        let n = d.fns.iter().filter(|f| f.declared_effects().iter().any(|x| x == e)).count();
        let (stroke, ink, extra, note) = match n {
            0 => (LINE, MUTED, " stroke-dasharray=\"5 4\"", "not reachable".to_string()),
            1 => (effect_colour(e), effect_colour(e), "", "1 function".to_string()),
            n => (effect_colour(e), effect_colour(e), "", format!("{} functions", n)),
        };
        out.push_str(&format!("  <g id=\"effect-{}\">\n", e));
        let ey = effect_y(i);
        rect(&mut out, [effects_x, ey, EFFECT_W, EFFECT_H], CARD, stroke, extra);
        text(&mut out, effects_x + PAD, ey + 29.0, 17.0, ink, BOLD, e);
        text(&mut out, effects_x + PAD, ey + 50.0, 12.0, MUTED, "", &note);
        out.push_str("  </g>\n");
    }

    out.push_str("  <g id=\"proven\">\n");
    rect(&mut out, [MARGIN, panel_y, panel_w, panel_h], CARD, if d.proven.is_empty() { LINE } else { PROVEN }, "");
    text(&mut out, MARGIN + PAD, panel_y + 28.0, SMALL, PROVEN, LABEL, "PROVEN AT CHECK TIME");
    let mut ly = panel_y + 58.0;
    for l in &proven {
        text(&mut out, MARGIN + PAD, ly, SIZE, if d.proven.is_empty() { MUTED } else { INK }, "", l);
        ly += ROW;
    }
    out.push_str("  </g>\n");
    if d.hidden > 0 {
        let s = if d.hidden == 1 { "" } else { "s" };
        text(&mut out, MARGIN, panel_y + panel_h + 26.0, 12.0, MUTED, "", &format!("+ {} pure helper function{} without contracts, not drawn", d.hidden, s));
    }
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::wrap;

    #[test]
    fn wrap_breaks_at_spaces_and_inside_long_words() {
        assert_eq!(wrap("aa bb cc", 5), ["aa bb", "  cc"]);
        assert_eq!(wrap("abcdefgh", 5), ["abcde", "  fgh"]);
        assert_eq!(wrap("", 5), [""]);
    }
}
