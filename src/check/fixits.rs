//! Fixes for what the checker finds (E02xx to E06xx). Where several would do they are all returned, most natural
//! first, and `recover::rank` keeps the ones that leave the program with the fewest errors.

use super::*;
use crate::repair::{camel, cut, distance, effect_alias, free, occurrences, snake, type_alias, words, END};

/// Beyond this the checker stops looking for names that are like the wrong ones. It takes about 50 ms.
const MAX_WORK: usize = 2_000_000;

/// A call that went wrong, and the types of its arguments.
#[derive(Clone, Copy)]
pub(super) struct Call<'c> {
    pub e: &'c Expr,
    /// All that stands before the `(`.
    pub callee: Span,
    pub args: &'c [Expr],
    pub ts: &'c [Ty],
}

/// Text to put around an expression.
#[derive(Clone)]
struct Wrap {
    title: String,
    before: String,
    after: String,
    /// What goes in must be an operand (`x?`, `x.f`), so anything looser needs parentheses.
    takes_operand: bool,
    /// What comes out is an operand.
    gives_operand: bool,
}

fn wrap(title: &str, template: &str, takes_operand: bool, gives_operand: bool) -> Wrap {
    let (before, after) = template.split_once('#').unwrap();
    Wrap { title: title.into(), before: before.into(), after: after.into(), takes_operand, gives_operand }
}

impl Wrap {
    /// `self` around `inner`.
    fn around(&self, inner: &Wrap) -> Wrap {
        let (l, r) = if self.takes_operand && !inner.gives_operand { ("(", ")") } else { ("", "") };
        Wrap {
            title: format!("{}, then {}", inner.title, self.title),
            before: format!("{}{}{}", self.before, l, inner.before),
            after: format!("{}{}{}", inner.after, r, self.after),
            takes_operand: inner.takes_operand,
            gives_operand: self.gives_operand,
        }
    }
}

fn is_operand(e: &Expr) -> bool {
    !matches!(e.kind, ExprKind::Binary(..) | ExprKind::Unary(..) | ExprKind::If(..) | ExprKind::Match(..))
}

/// The expression a block ends with.
pub(super) fn tail(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Block(_, t) => tail(t),
        _ => e,
    }
}

pub(super) fn hole(span: Span) -> Fix {
    Fix::suggested("leave a hole", vec![Edit::replace(span, "todo()")])
}

fn renames<'n>(span: Span, names: impl IntoIterator<Item = &'n str>) -> Vec<Fix> {
    names.into_iter().map(|n| Fix::suggested(format!("write `{}`", n), vec![Edit::replace(span, n)])).collect()
}

/// A type with its unknown parts filled in, to write in a signature.
fn written(t: &Ty) -> String {
    fn fill(t: &Ty) -> Ty {
        match t {
            Ty::Unknown | Ty::Never => Ty::Int,
            Ty::Option(t) => Ty::Option(Box::new(fill(t))),
            Ty::List(t) => Ty::List(Box::new(fill(t))),
            Ty::Result(a, b) => Ty::Result(Box::new(fill(a)), Box::new(if **b == Ty::Unknown { Ty::Text } else { fill(b) })),
            t => t.clone(),
        }
    }
    fill(t).to_string()
}

/// Removes entry `i` of a comma-separated list, and the comma that went with it.
fn unlist(list: &[(String, Span)], i: usize) -> Edit {
    Edit::delete(match i {
        0 if list.len() > 1 => Span::new(list[0].1.start, list[1].1.start),
        0 => list[0].1,
        _ => Span::new(list[i - 1].1.end, list[i].1.end),
    })
}

/// Where a name occurs in a machine. Searching the machine for every state that is wrong takes for ever in a big one.
#[derive(Default)]
pub(super) struct Place<'m> {
    /// Its index in `states`, if it is a state, and in `finals`.
    pub listed: Option<usize>,
    pub last: Option<usize>,
    trans: Vec<&'m Trans>,
    nevers: Vec<&'m Never>,
    name: &'m str,
}
pub(super) type Places<'m> = HashMap<&'m str, Place<'m>>;

impl<'m> Place<'m> {
    pub fn all(m: &'m Machine) -> Places<'m> {
        let mut all = Places::new();
        let mut at = |name: &'m (String, Span), add: &mut dyn FnMut(&mut Place<'m>)| {
            add(all.entry(&name.0).or_insert_with(|| Place { name: &name.0, ..Place::default() }));
        };
        m.states.iter().enumerate().for_each(|(i, s)| at(s, &mut |p| _ = p.listed.get_or_insert(i)));
        m.finals.iter().enumerate().for_each(|(i, f)| at(f, &mut |p| _ = p.last.get_or_insert(i)));
        for t in &m.trans {
            at(&t.from, &mut |p| p.trans.push(t));
            if t.to.0 != t.from.0 {
                at(&t.to, &mut |p| p.trans.push(t));
            }
        }
        for n in &m.nevers {
            at(&n.from, &mut |p| p.nevers.push(n));
            if n.to.0 != n.from.0 {
                at(&n.to, &mut |p| p.nevers.push(n));
            }
        }
        all
    }
    /// The transitions out of it.
    fn out(&self) -> impl Iterator<Item = &'m Trans> + '_ {
        self.trans.iter().copied().filter(|t| t.from.0 == self.name)
    }
}

impl Checker<'_> {
    fn slice(&self, s: Span) -> &str {
        &self.src[s.start..s.end]
    }
    /// The candidates that `name` could be a slip for, closest first.
    pub(super) fn near<'n>(&self, name: &str, candidates: impl IntoIterator<Item = &'n str>) -> Vec<&'n str> {
        let mut v: Vec<(usize, &str)> = vec![];
        let (most, mut work) = (((name.len() + 1) / 3).max(1), self.work.get());
        // With thousands of wrong names in a file of thousands of names, the first ones will have to do.
        for c in candidates.into_iter().take_while(|_| self.work.get() < MAX_WORK) {
            let part = c.len().min(name.len()) > 2 && (c.contains(name) || name.contains(c));
            work += 2;
            if c == name || !part && c.len().abs_diff(name.len()) > most {
                continue;
            }
            let d = distance(name, c);
            work += 8;
            if d <= most && d < c.len() || part {
                v.push((if part { d.min(2) } else { d }, c));
            }
        }
        self.work.set(work);
        v.sort();
        v.dedup();
        v.into_iter().map(|(_, c)| c).take(3).collect()
    }
    fn cut(&self, s: Span) -> Edit {
        cut(self.src, s)
    }
    /// Adds items at the end of the file.
    fn append(&self, text: String) -> Edit {
        let gap = if self.src.ends_with('\n') { "" } else { "\n" };
        Edit::insert(self.src.len(), format!("{}{}\n", gap, text))
    }
    fn fresh(&self, name: &str) -> String {
        let words = self.words.get_or_init(|| {
            let src = self.src;
            self.work.set(self.work.get() + src.len());
            words(src, 0).into_iter().map(|s| &src[s.start..s.end]).collect()
        });
        self.numbered(name, "_", |n| words.contains(n))
    }
    /// The first of `name` with a number that is not taken. Every copy of a thing asks for the same one.
    fn numbered(&self, name: &str, gap: &str, taken: impl Fn(&str) -> bool) -> String {
        let find = || (2..).map(|n| format!("{}{}{}", name, gap, n)).find(|n| !taken(n)).unwrap();
        self.free.borrow_mut().entry(format!("{}{}", name, gap)).or_insert_with(find).clone()
    }

    // ---- E0201: from the type there is to the type that is wanted ----

    /// What can be got out of a value of type `t`.
    fn exits(&self, t: &Ty, cx: &FnCx) -> Vec<(Ty, Wrap)> {
        let mut v = vec![];
        match t {
            Ty::Int => v.push((Ty::Text, wrap("convert it with `text.from_int`", "text.from_int(#)", false, true))),
            Ty::Option(x) => v.push(((**x).clone(), wrap("take the value out with a `match`", "match # { Some(x) => x, None => todo() }", false, false))),
            Ty::Result(x, e) => {
                if self.can_try(e, cx) {
                    v.push(((**x).clone(), wrap("take the value out with `?`", "#?", true, true)));
                }
                v.push(((**x).clone(), wrap("take the value out with a `match`", "match # { Ok(x) => x, Err(_) => todo() }", false, false)));
            }
            Ty::Named(n) => {
                for (f, ft) in self.records.get(n).into_iter().flatten() {
                    v.push((ft.clone(), wrap(&format!("take its field `{}`", f), &format!("#.{}", f), true, true)));
                }
            }
            _ => {}
        }
        v
    }
    /// What a value of type `t` can be made from.
    fn entries(&self, t: &Ty) -> Vec<(Ty, Wrap)> {
        let mut v = vec![];
        match t {
            Ty::Option(x) => v.push(((**x).clone(), wrap("wrap it in `Some`", "Some(#)", false, true))),
            Ty::Result(x, e) => {
                v.push(((**x).clone(), wrap("wrap it in `Ok`", "Ok(#)", false, true)));
                if **e != Ty::Unknown {
                    v.push(((**e).clone(), wrap("wrap it in `Err`", "Err(#)", false, true)));
                }
            }
            Ty::List(x) => v.push(((**x).clone(), wrap("put it in a list", "[#]", false, true))),
            Ty::Named(n) => {
                if let Some([(f, ft)]) = self.records.get(n).map(Vec::as_slice) {
                    v.push((ft.clone(), wrap(&format!("wrap it in `{}`", n), &format!("{} {{ {}: # }}", n, f), false, true)));
                }
                for (name, fields) in self.sums.get(n).into_iter().flatten() {
                    if let [ft] = fields.as_slice() {
                        v.push((ft.clone(), wrap(&format!("wrap it in `{}`", name), &format!("{}(#)", name), false, true)));
                    }
                }
            }
            _ => {}
        }
        v
    }
    fn can_try(&self, err: &Ty, cx: &FnCx) -> bool {
        !cx.in_contract && (cx.in_test || matches!(&cx.ret, Some(Ty::Result(_, e)) if compat(err, e)))
    }
    fn conversions(&self, have: &Ty, want: &Ty, cx: &FnCx, steps: usize) -> Vec<Wrap> {
        let mut v = match (have, want) {
            (Ty::Int, Ty::Bool) => vec![wrap("compare it with 0", "# != 0", true, false)],
            (Ty::Text, Ty::Bool) => vec![wrap("ask whether it is empty", "text.len(#) > 0", false, false)],
            (Ty::List(_), Ty::Bool) => vec![wrap("ask whether it is empty", "list.len(#) > 0", false, false)],
            (Ty::Result(..), Ty::Bool) => vec![wrap("ask whether it is `Ok`", "is_ok(#)", false, true)],
            (Ty::Option(_), Ty::Bool) => vec![wrap("ask whether there is one", "match # { Some(_) => true, None => false }", false, false)],
            (Ty::Bool, Ty::Int) => vec![wrap("turn it into a number", "if # { 1 } else { 0 }", false, false)],
            (Ty::Bool, Ty::Text) => vec![wrap("turn it into text", "if # { \"true\" } else { \"false\" }", false, false)],
            (Ty::Option(a), Ty::Result(b, _)) if compat(a, b) => {
                vec![wrap("turn it into a `Result`", "match # { Some(x) => Ok(x), None => Err(todo()) }", false, false)]
            }
            (Ty::Result(a, _), Ty::Option(b)) if compat(a, b) => {
                vec![wrap("turn it into an `Option`", "match # { Ok(x) => Some(x), Err(_) => None }", false, false)]
            }
            (_, Ty::Unit) => vec![wrap("drop the value", "{ #; () }", false, true)],
            _ => vec![],
        };
        let (entries, exits) = (self.entries(want), self.exits(have, cx));
        v.extend(entries.iter().filter(|(t, _)| compat(have, t)).map(|(_, w)| w.clone()));
        v.extend(exits.iter().filter(|(t, _)| compat(t, want)).map(|(_, w)| w.clone()));
        if steps > 1 && v.is_empty() {
            for (t, outer) in &entries {
                v.extend(self.conversions(have, t, cx, steps - 1).iter().map(|inner| outer.around(inner)));
            }
            for (t, inner) in &exits {
                v.extend(self.conversions(t, want, cx, steps - 1).iter().map(|outer| outer.around(inner)));
            }
        }
        v.truncate(4);
        v
    }
    /// Fixes for `e`, which has type `have` where `want` should be. `operand`: an operator or a suffix applies to it.
    pub(super) fn convert(&self, e: &Expr, have: &Ty, want: &Ty, cx: &FnCx, operand: bool) -> Vec<Fix> {
        let mut v = vec![];
        match (&e.kind, want) {
            (ExprKind::Str(s), Ty::Int) if s.trim().parse::<i64>().is_ok() => {
                v.push(Fix::suggested("remove the quotes", vec![Edit::replace(e.span, s.trim())]));
            }
            (ExprKind::Int(i), Ty::Text) => v.push(Fix::suggested("put it in quotes", vec![Edit::replace(e.span, format!("\"{}\"", i))])),
            (ExprKind::Int(i @ 0..=1), Ty::Bool) => v.push(Fix::suggested(format!("write `{}`", *i == 1), vec![Edit::replace(e.span, (*i == 1).to_string())])),
            _ => {}
        }
        for w in self.conversions(have, want, cx, 2) {
            let (mut before, mut after) = (w.before.clone(), w.after.clone());
            if w.takes_operand && !is_operand(e) {
                before.push('(');
                after.insert(0, ')');
            }
            if operand && !w.gives_operand {
                before.insert(0, '(');
                after.push(')');
            }
            v.push(Fix::suggested(w.title, vec![Edit::insert(e.span.start, before), Edit::insert(e.span.end, after)]));
        }
        v.push(hole(e.span));
        v
    }
    /// The same for the last expression of a block, where `; ()` is the tidy way to drop a value.
    pub(super) fn convert_tail(&self, block: &Expr, have: &Ty, want: &Ty, cx: &FnCx) -> Vec<Fix> {
        let e = tail(block);
        let mut v = self.convert(e, have, want, cx, false);
        if *want == Ty::Unit && matches!(block.kind, ExprKind::Block(..)) {
            v.insert(0, Fix::suggested("end the block with `()`", vec![Edit::insert(e.span.end, "; ()")]));
        }
        v
    }
    /// Fixes for a fn whose body has type `have`: convert the value, or change the signature.
    pub(super) fn wrong_return(&self, f: &FnDecl, have: &Ty, want: &Ty, cx: &FnCx) -> Vec<Fix> {
        let mut v = self.convert_tail(&f.body, have, want, cx);
        let hole = v.pop().unwrap();
        let ret = Fix::suggested(format!("return `{}`", written(have)), vec![Edit::replace(f.ret.span, written(have))]);
        // Nobody works out a value only to drop it, unless it comes with an effect.
        let last = tail(&f.body).span;
        let only_a_value = *want == Ty::Unit && !cx.calls.iter().any(|c| !c.effects.is_empty() && last.start <= c.span.start && c.span.end <= last.end);
        v.insert(if only_a_value { 0 } else { v.len() }, ret);
        v.push(hole);
        v
    }
    pub(super) fn wrong_annotation(&self, ann: &TypeExpr, have: &Ty) -> Fix {
        Fix::suggested(format!("change the annotation to `{}`", written(have)), vec![Edit::replace(ann.span, written(have))])
    }

    // ---- E0202: names ----

    pub(super) fn unknown_name(&self, n: &str, span: Span, env: &[(String, Ty)]) -> Vec<Fix> {
        let mut v = vec![];
        if let Some(f) = self.fns.get(n) {
            let holes = vec!["todo()"; f.params.len()].join(", ");
            v.push(Fix::suggested("call it", vec![Edit::insert(span.end, format!("({})", holes))]));
        }
        match n {
            "null" | "nil" | "none" | "undefined" | "nothing" => v.extend(renames(span, ["None"])),
            "return" | "break" | "continue" | "pass" | "unit" | "void" => v.extend(renames(span, ["()"])),
            _ => {}
        }
        v.extend(renames(span, self.near(n, env.iter().rev().map(|(k, _)| k.as_str()))));
        v.push(hole(span));
        v
    }
    /// Renames a variable that has the name of a namespace, throughout the fn or test it is in.
    pub(super) fn unhide(&self, ns: &str, item: Span) -> Fix {
        let name = if occurrences(self.src, &format!("{}_", ns), 0).is_empty() { format!("{}_", ns) } else { self.fresh(ns) };
        let calls = |s: &Span| HOST.iter().any(|h| self.src[s.start..].starts_with(h));
        let uses = occurrences(&self.src[..item.end], ns, item.start).into_iter().filter(|s| !calls(s));
        Fix::suggested(format!("rename the variable to `{}`", name), uses.map(|s| Edit::replace(s, name.clone())).collect())
    }
    pub(super) fn unknown_upper(&self, n: &str, span: Span) -> Vec<Fix> {
        let mut v = match n {
            "True" | "TRUE" => renames(span, ["true"]),
            "False" | "FALSE" => renames(span, ["false"]),
            "Null" | "Nil" | "Nothing" | "Undefined" => renames(span, ["None"]),
            _ => vec![],
        };
        let mut names: Vec<&str> = self.variant_of.keys().map(String::as_str).collect();
        names.sort();
        v.extend(renames(span, self.near(n, names)));
        v.push(hole(span));
        v
    }
    /// `Type.Variant`, where the type has no such variant.
    pub(super) fn unknown_variant(&self, ty: &str, n: &str, e: Span) -> Vec<Fix> {
        let span = Span::new(e.end - n.len(), e.end);
        let mut v = renames(span, self.near(n, self.sums[ty].iter().map(|(v, _)| v.as_str())));
        if let Some(last) = self.variants.get(ty).filter(|_| n.starts_with(|c: char| c.is_ascii_uppercase())) {
            v.push(Fix::suggested(format!("add the variant to `{}`", ty), vec![Edit::insert(last.end, format!(" | {}", n))]));
        }
        v.push(hole(e));
        v
    }
    /// `Name(..)`, where `Name` is not a variant.
    pub(super) fn unknown_constructor(&self, n: &str, call: Call) -> Vec<Fix> {
        let Call { e, callee, args, .. } = call;
        let mut v = vec![];
        if n == "None" {
            return vec![Fix::suggested("write `None`", vec![Edit::delete(Span::new(callee.end, e.span.end))])];
        }
        if let Some(fields) = self.records.get(n).filter(|f| f.len() == args.len()) {
            v.push(self.record_call(n, fields, e, args));
        }
        if matches!(type_alias(n), Some("Text")) && args.len() == 1 {
            v.extend(renames(callee, ["text.from_int"]));
        }
        if type_alias(n).is_some() && args.len() == 1 {
            let (a, z) = (args[0].span, e.span);
            v.push(Fix::suggested("remove the conversion", vec![Edit::delete(Span::new(z.start, a.start)), Edit::delete(Span::new(a.end, z.end))]));
        }
        v.extend(self.unknown_upper(n, callee));
        v.pop();
        v.push(hole(e.span));
        v
    }
    /// `P(1, 2)` to `P { x: 1, y: 2 }`.
    fn record_call(&self, n: &str, fields: &[(String, Ty)], e: &Expr, args: &[Expr]) -> Fix {
        let mut edits = vec![Edit::replace(Span::new(e.span.start, args[0].span.start), format!("{} {{ {}: ", n, fields[0].0))];
        for (w, f) in args.windows(2).zip(&fields[1..]) {
            edits.push(Edit::replace(Span::new(w[0].span.end, w[1].span.start), format!(", {}: ", f.0)));
        }
        edits.push(Edit::replace(Span::new(args[args.len() - 1].span.end, e.span.end), " }"));
        Fix::suggested("write a record literal", edits)
    }
    /// `Name.member(..)`, where that is neither an event nor a variant.
    pub(super) fn unknown_member(&self, ty: &str, m: &str, call: Call, cx: &FnCx) -> Vec<Fix> {
        let Call { e, callee, args, .. } = call;
        let ns = match type_alias(ty).unwrap_or(ty) {
            "List" => "list",
            "Text" => "text",
            "IO" | "Io" | "Console" => "io",
            "Time" | "Date" | "Clock" => "time",
            "Net" | "Http" => "net",
            _ => "",
        };
        if HOST.contains(&format!("{}.{}", ns, m).as_str()) {
            return renames(Span::new(callee.start, callee.start + ty.len()), [ns]);
        }
        if !ns.is_empty() {
            return self.unknown_host(ns, m, call);
        }
        let mut v = vec![];
        if let Some(x) = self.machines.get(ty).filter(|_| args.is_empty()) {
            v.push(Fix::suggested("start in the initial state", vec![Edit::replace(e.span, format!("{}.{}", ty, x.initial.0))]));
        }
        if let Some(fields) = self.records.get(ty).filter(|f| f.len() == args.len()) {
            v.push(self.record_call(ty, fields, e, args));
        }
        if let Some(vs) = self.sums.get(ty) {
            v.extend(renames(Span::new(callee.end - m.len(), callee.end), self.near(m, vs.iter().map(|(v, _)| v.as_str()))));
            v.push(hole(e.span));
            return v;
        }
        v.extend(self.unknown_call(m, call, cx));
        v
    }
    pub(super) fn unknown_event(&self, m: &Machine, event: &str, callee: Span, e: &Expr, args: &[Expr]) -> Vec<Fix> {
        if args.is_empty() {
            let start = format!("{}.{}", m.name, m.initial.0);
            return vec![Fix::suggested("start in the initial state", vec![Edit::replace(e.span, start)]), hole(e.span)];
        }
        let span = Span::new(callee.end - event.len(), callee.end);
        let mut events: Vec<&str> = m.trans.iter().map(|t| t.event.as_str()).collect();
        events.sort_by_key(|x| distance(event, x));
        events.dedup();
        let mut v = renames(span, events.into_iter().take(3));
        v.push(hole(e.span));
        v
    }

    /// A call to something that is not there.
    pub(super) fn unknown_call(&self, n: &str, call: Call, cx: &FnCx) -> Vec<Fix> {
        let Call { e, callee, args, ts } = call;
        let mut v = self.library_call(n, call);
        let names: Vec<&str> = self.fn_order.iter().map(|f| f.name.as_str()).collect();
        v.extend(renames(callee, self.near(n, names.into_iter().chain(["assert", "is_ok", "is_err"]))));
        v.extend(self.stubs(n, args, ts, cx, if self.slice(callee) == n { vec![] } else { vec![Edit::replace(callee, n)] }));
        v.push(hole(e.span));
        v
    }
    /// Defines the missing fn. Only its return type is a guess, so there is one fix for each.
    fn stubs(&self, n: &str, args: &[Expr], ts: &[Ty], cx: &FnCx, call: Vec<Edit>) -> Vec<Fix> {
        let name = snake(n);
        if reserved(&name) {
            return vec![];
        }
        let body = match (name.as_str(), ts.len()) {
            ("abs", 1) => Some("fn abs(n: Int) -> Int { if n < 0 { -n } else { n } }"),
            ("max", 2) => Some("fn max(a: Int, b: Int) -> Int { if a > b { a } else { b } }"),
            ("min", 2) => Some("fn min(a: Int, b: Int) -> Int { if a < b { a } else { b } }"),
            _ => None,
        };
        let fix = |title: String, text: String| {
            let mut edits = call.clone();
            edits.push(self.append(text));
            Fix::suggested(title, edits)
        };
        let mut v: Vec<Fix> = body.map(|b| fix(format!("define a fn `{}`", name), b.to_string())).into_iter().collect();
        let mut used: Vec<String> = vec![];
        for (i, a) in args.iter().enumerate() {
            let p = match &a.kind {
                ExprKind::Var(x) | ExprKind::Field(_, x) if !used.contains(x) && x.starts_with(|c: char| c.is_ascii_lowercase()) => x.clone(),
                _ => format!("x{}", i + 1),
            };
            used.push(p);
        }
        let params: Vec<String> = used.iter().zip(ts).map(|(p, t)| format!("{}: {}", p, written(t))).collect();
        let mut rets = vec![Ty::Int, Ty::Bool, Ty::Text, Ty::Unit];
        rets.extend(cx.ret.clone());
        rets.extend(ts.first().cloned());
        rets.push(Ty::Result(Box::new(Ty::Unit), Box::new(Ty::Text)));
        let mut seen = BTreeSet::new();
        for r in rets.iter().map(written) {
            if seen.insert(r.clone()) {
                let title = format!("define a fn `{}` that returns `{}`, with a hole for its body", name, r);
                v.push(fix(title, format!("fn {}({}) -> {} {{ todo() }}", name, params.join(", "), r)));
            }
        }
        v
    }
    /// Calls to other languages' libraries that tato has an equivalent for.
    fn library_call(&self, n: &str, call: Call) -> Vec<Fix> {
        let Call { e, callee, args, ts } = call;
        let on_text = ts.first() == Some(&Ty::Text);
        let name = match n {
            "print" | "println" | "printf" | "puts" | "echo" | "log" | "info" | "debug" | "write" | "writeln" | "print_line" | "display" | "output" => {
                "io.print"
            }
            "len" | "length" | "size" | "count" if on_text => "text.len",
            "len" | "length" | "size" | "count" => "list.len",
            "str" | "string" | "to_string" | "int_to_string" | "to_text" | "int_to_text" | "from_int" | "show" | "itoa" | "format" => "text.from_int",
            "push" | "append" | "cons" => "list.push",
            "get" | "nth" | "at" => "list.get",
            "now" | "timestamp" | "time" | "current_time" | "unix_time" => "time.now",
            "post" | "http_post" | "fetch" | "send" | "request" => "net.post",
            "assert_true" | "ensure" | "check" | "expect" => "assert",
            "some" => "Some",
            "ok" => "Ok",
            "err" => "Err",
            "isok" => "is_ok",
            "iserr" => "is_err",
            _ => "",
        };
        let mut v = if name.is_empty() { vec![] } else { renames(callee, [name]) };
        // `template` with the arguments put in for `#`, keeping their text where it is.
        let mut rewrite = |template: &str| {
            let parts: Vec<&str> = template.split('#').collect();
            let mut edits = vec![Edit::replace(Span::new(e.span.start, args[0].span.start), parts[0])];
            for i in 1..args.len() {
                edits.push(Edit::replace(Span::new(args[i - 1].span.end, args[i].span.start), parts[i]));
            }
            edits.push(Edit::replace(Span::new(args[args.len() - 1].span.end, e.span.end), parts[args.len()]));
            v.push(Fix::suggested(format!("write `{}`", template.replace('#', "..")), edits));
        };
        match (n, args.len()) {
            ("assert_eq" | "assert_equal" | "assert_equals" | "expect_eq", 2) => rewrite("assert(# == #)"),
            ("assert_ne" | "assert_not_equal", 2) => rewrite("assert(# != #)"),
            ("assert_false" | "assert_not", 1) => rewrite("assert(!(#))"),
            ("assert_ok", 1) => rewrite("assert(is_ok(#))"),
            ("assert_err" | "assert_error", 1) => rewrite("assert(is_err(#))"),
            ("is_some", 1) => rewrite("(match # { Some(_) => true, None => false })"),
            ("is_none", 1) => rewrite("(match # { Some(_) => false, None => true })"),
            ("unwrap_or", 2) => rewrite("(match # { Some(x) => x, None => # })"),
            ("is_empty", 1) => rewrite(if on_text { "(text.len(#) == 0)" } else { "(list.len(#) == 0)" }),
            ("head" | "first", 1) => rewrite("list.get(#, 0)"),
            ("concat" | "join", 2) => rewrite("(# + #)"),
            ("not", 1) => rewrite("!(#)"),
            ("mod" | "rem", 2) => {
                let (a, b) = (self.slice(args[0].span), self.slice(args[1].span));
                v.push(Fix::suggested("spell out the remainder", vec![Edit::replace(e.span, format!("({} - {} / {} * {})", a, a, b, b))]));
            }
            _ => {}
        }
        v
    }

    /// `x.f(..)`, which has no meaning of its own: functions are called by name.
    pub(super) fn method(&self, base: &Expr, bt: &Ty, m: &str, call: Call, cx: &FnCx) -> Vec<Fix> {
        let Call { e, args, ts, .. } = call;
        let mut v = vec![];
        let (lp, rp) = if is_operand(base) { ("", "") } else { ("(", ")") };
        // `x.f(a)` as `before x after`, dropping the call.
        let mut around = |title: &str, before: &str, after: &str| {
            v.push(Fix::suggested(title, vec![Edit::insert(e.span.start, before), Edit::replace(Span::new(base.span.end, e.span.end), after)]));
        };
        let arg = args.first().map_or("todo()", |a| self.slice(a.span));
        match (bt, m) {
            (_, "clone" | "copy" | "to_owned" | "into" | "iter" | "collect" | "as_ref" | "borrow" | "deref" | "into_iter") => around("remove the call", "", ""),
            (Ty::Text, "to_string" | "as_str" | "to_text") => around("remove the call", "", ""),
            (Ty::List(_), "is_empty") => around("ask `list.len`", "(list.len(", ") == 0)"),
            (Ty::Text, "is_empty") => around("ask `text.len`", "(text.len(", ") == 0)"),
            (Ty::List(_), "first" | "head") => around("use `list.get`", "list.get(", ", 0)"),
            (Ty::List(_), "last") => around("use `list.get`", "list.get(", &format!(", list.len({}) - 1)", self.slice(base.span))),
            (Ty::Int, "abs") => {
                around("compare it with 0", &format!("(if {} < 0 {{ -", self.slice(base.span)), &format!(" }} else {{ {} }})", self.slice(base.span)))
            }
            (Ty::Int, "max") => around("compare them", &format!("(if {} > {} {{ ", self.slice(base.span), arg), &format!(" }} else {{ {} }})", arg)),
            (Ty::Int, "min") => around("compare them", &format!("(if {} < {} {{ ", self.slice(base.span), arg), &format!(" }} else {{ {} }})", arg)),
            (Ty::Option(_), "unwrap" | "expect" | "get" | "value") => around("use a `match`", "(match ", " { Some(x) => x, None => todo() })"),
            (Ty::Option(_), "unwrap_or" | "get_or_else" | "or_else" | "unwrap_or_else" | "or") => {
                around("use a `match`", "(match ", &format!(" {{ Some(x) => x, None => {} }})", arg))
            }
            (Ty::Option(_), "is_some") => around("use a `match`", "(match ", " { Some(_) => true, None => false })"),
            (Ty::Option(_), "is_none") => around("use a `match`", "(match ", " { Some(_) => false, None => true })"),
            (Ty::Option(_), "ok_or" | "ok_or_else") => around("use a `match`", "(match ", &format!(" {{ Some(x) => Ok(x), None => Err({}) }})", arg)),
            (Ty::Result(_, err), "unwrap" | "expect") => {
                if self.can_try(err, cx) {
                    around("use `?`", lp, &format!("{}?", rp));
                }
                around("use a `match`", "(match ", " { Ok(x) => x, Err(_) => todo() })");
            }
            (Ty::Result(..), "unwrap_or") => around("use a `match`", "(match ", &format!(" {{ Ok(x) => x, Err(_) => {} }})", arg)),
            (Ty::Result(..), "ok") => around("use a `match`", "(match ", " { Ok(x) => Some(x), Err(_) => None })"),
            (Ty::Result(_, t), "unwrap_err") if **t != Ty::Unknown => around("use a `match`", "(match ", " { Ok(_) => todo(), Err(x) => x })"),
            _ => {}
        }
        // `x.f(a)` as `f(x, a)`
        let call = |f: &str| {
            let gap = Span::new(base.span.end, args.first().map_or(e.span.end, |a| a.span.start));
            vec![Edit::insert(e.span.start, format!("{}(", f)), Edit::replace(gap, if args.is_empty() { ")" } else { ", " })]
        };
        let host = match (bt, m) {
            (Ty::List(_), "len" | "length" | "size" | "count") => Some("list.len"),
            (Ty::List(_), "get" | "at" | "nth") => Some("list.get"),
            (Ty::List(_), "push" | "append" | "add") => Some("list.push"),
            (Ty::Text, "len" | "length" | "size" | "count") => Some("text.len"),
            (Ty::Int, "to_string" | "to_text" | "str" | "show" | "format") => Some("text.from_int"),
            (Ty::Result(..), "is_ok" | "is_err") => Some(m),
            _ => None,
        };
        if let Some(f) = host {
            v.push(Fix::suggested(format!("call `{}`", f), call(f)));
        }
        if let Ty::Named(n) = bt {
            if self.machines.get(n).is_some_and(|x| x.trans.iter().any(|t| t.event == m)) {
                v.push(Fix::suggested(format!("call `{}.{}`", n, m), call(&format!("{}.{}", n, m))));
            }
        }
        let name = snake(m);
        if self.fns.contains_key(&name) {
            v.push(Fix::suggested(format!("call `{}`", name), call(&name)));
        } else if v.is_empty() {
            let (mut all, mut types) = (vec![base.clone()], vec![bt.clone()]);
            all.extend(args.iter().cloned());
            types.extend(ts.iter().cloned());
            v.extend(self.stubs(&name, &all, &types, cx, call(&name)));
        }
        v.push(hole(e.span));
        v
    }

    pub(super) fn unknown_host(&self, ns: &str, m: &str, call: Call) -> Vec<Fix> {
        let Call { e, callee, args, .. } = call;
        let member = Span::new(callee.end - m.len(), callee.end);
        let same = match (ns, m) {
            ("list", "new" | "empty" | "create" | "nil") if args.is_empty() => return vec![Fix::suggested("write `[]`", vec![Edit::replace(e.span, "[]")])],
            ("io", _) => "print",
            ("time", _) => "now",
            ("net", _) => "post",
            (_, "length" | "size" | "count") => "len",
            ("list", "append" | "add" | "cons" | "concat" | "insert" | "set") => "push",
            ("list", "nth" | "at" | "index" | "find") => "get",
            ("text", "to_string" | "of_int" | "from" | "str" | "int" | "show" | "format" | "from_bool" | "from_num") => "from_int",
            _ => "",
        };
        let mut v = if same.is_empty() { vec![] } else { renames(member, [same]) };
        v.extend(self.library_call(m, call));
        v.extend(renames(callee, self.near(&format!("{}.{}", ns, m), HOST.iter().copied())));
        v.push(hole(e.span));
        v
    }

    // ---- E0203: types ----

    pub(super) fn unknown_type(&self, t: &TypeExpr, names: &BTreeMap<String, Span>) -> Vec<Fix> {
        let name = Span::new(t.span.start, t.span.start + t.name.len());
        let mut v = vec![];
        if let Some(a) = type_alias(&t.name) {
            let args = match (a, t.args.len()) {
                ("List" | "Option", 0) => "<Int>",
                ("Result", 0) => "<Unit, Text>",
                _ => "",
            };
            v.push(Fix::suggested(format!("write `{}`", a), vec![Edit::replace(name, format!("{}{}", a, args))]));
        }
        v.extend(renames(name, self.near(&t.name, names.keys().map(String::as_str))));
        if let ([a, b], Some((list, item, first, second))) = (
            t.args.as_slice(),
            match t.name.to_ascii_lowercase().as_str() {
                "map" | "dict" | "dictionary" | "hashmap" | "btreemap" | "hash" | "table" => Some((true, "Entry", "key", "value")),
                "pair" | "tuple" | "tuple2" => Some((false, "Pair", "first", "second")),
                _ => None,
            },
        ) {
            if !names.contains_key(item) && !self.variant_of.contains_key(item) {
                let (whole, new) = (self.slice(t.span), if list { format!("List<{}>", item) } else { item.to_string() });
                let mut edits: Vec<Edit> = self.src.match_indices(whole).map(|(i, _)| Edit::replace(Span::new(i, i + whole.len()), new.clone())).collect();
                edits.push(self.append(format!("type {} = {{ {}: {}, {}: {} }}", item, first, self.slice(a.span), second, self.slice(b.span))));
                v.push(Fix::suggested(if list { "make it a list of records: there are no maps" } else { "make it a record" }, edits));
            }
        }
        // `T` and `Any` have no counterpart, but the nearest thing to a fresh type is a fresh type.
        if t.args.is_empty() && t.name.len() > 1 && !self.variant_of.contains_key(&t.name) {
            v.push(Fix::suggested("declare it, as a type with one value", vec![self.append(format!("type {} = {}", t.name, t.name))]));
        }
        v.extend(["Int", "Text"].map(|n| Fix::suggested(format!("write `{}`", n), vec![Edit::replace(t.span, n)])));
        v
    }
    pub(super) fn type_arity(&self, t: &TypeExpr, want: usize, names: &BTreeMap<String, Span>) -> Vec<Fix> {
        if t.args.len() > want {
            let end = if want == 0 { t.span.start + t.name.len() } else { t.args[want - 1].span.end };
            let close = if want == 0 { t.span.end } else { t.span.end - 1 };
            return vec![Fix::suggested("remove the extra type arguments", vec![Edit::delete(Span::new(end, close))])];
        }
        if t.args.is_empty() {
            let mut inner = vec!["Int", "Text", "Bool"];
            inner.extend(names.keys().map(String::as_str).filter(|n| self.records.contains_key(*n) || self.sums.contains_key(*n)).take(4));
            let second = if want == 2 { ", Text" } else { "" };
            let fix = |n: &str| Fix::suggested(format!("write `{}<{}{}>`", t.name, n, second), vec![Edit::insert(t.span.end, format!("<{}{}>", n, second))]);
            return inner.into_iter().map(fix).collect();
        }
        vec![Fix::suggested("add `Text` as the error type", vec![Edit::insert(t.span.end - 1, ", Text")])]
    }
    /// `Name { .. }`, where `Name` is not a record.
    pub(super) fn not_a_record(&self, e: &Expr, n: &str, fields: &[(String, Expr)], ts: &[Ty]) -> Vec<Fix> {
        let name = Span::new(e.span.start, e.span.start + n.len());
        let given: BTreeSet<&str> = fields.iter().map(|f| f.0.as_str()).collect();
        let mut v = vec![];
        if let Some((_, takes)) = self.variant_of.get(n) {
            if takes.is_empty() {
                v.push(Fix::suggested(format!("`{}` takes no values", n), vec![Edit::delete(Span::new(name.end, e.span.end))]));
            } else {
                // `Name { a: x, b: y }` to `Name(x, y)`, leaving `x` and `y` alone.
                let mut edits = vec![Edit::replace(Span::new(name.end, fields[0].1.span.start), "(")];
                edits.extend(fields.windows(2).map(|w| Edit::replace(Span::new(w[0].1.span.end, w[1].1.span.start), ", ")));
                edits.push(Edit::replace(Span::new(fields[fields.len() - 1].1.span.end, e.span.end), ")"));
                v.push(Fix::suggested("give the values by position", edits));
            }
        }
        let mut records: Vec<&str> = self.records.keys().map(String::as_str).collect();
        records.sort();
        let same = records.iter().copied().filter(|r| self.records[*r].iter().map(|f| f.0.as_str()).collect::<BTreeSet<_>>() == given).collect::<Vec<_>>();
        v.extend(renames(name, same));
        v.extend(renames(name, self.near(n, records)));
        if !self.sums.contains_key(n) && type_alias(n).is_none() {
            let decl: Vec<String> = fields.iter().zip(ts).map(|((f, _), t)| format!("{}: {}", f, written(t))).collect();
            v.push(Fix::suggested("declare the record", vec![self.append(format!("type {} = {{ {} }}", n, decl.join(", ")))]));
        }
        v.push(hole(e.span));
        v
    }

    // ---- E0205: arguments ----

    /// `open` is where the `(` should be, for a name used without one.
    pub(super) fn missing_args(&self, span: Span, n: usize) -> Vec<Fix> {
        vec![Fix::suggested("add the arguments", vec![Edit::insert(span.end, format!("({})", vec!["todo()"; n.max(1)].join(", ")))])]
    }
    pub(super) fn arity(&self, call: Call, want: &[Ty], names: &[String], env: &[(String, Ty)]) -> Vec<Fix> {
        let Call { e, callee, args, ts } = call;
        let fits = |skip: Option<usize>, gap: Option<usize>| {
            let given = ts.iter().enumerate().filter(|(i, _)| Some(*i) != skip).map(|(_, t)| t);
            let slots = want.iter().enumerate().filter(|(i, _)| Some(*i) != gap).map(|(_, t)| t);
            given.zip(slots).all(|(t, w)| compat(t, w))
        };
        let mut v = vec![];
        if args.len() > want.len() {
            let remove = |i: usize, j: usize| {
                let span = match i {
                    0 if j + 1 < args.len() => Span::new(args[0].span.start, args[j + 1].span.start),
                    0 => Span::new(args[0].span.start, args[j].span.end),
                    _ => Span::new(args[i - 1].span.end, args[j].span.end),
                };
                vec![Edit::delete(span)]
            };
            if args.len() == want.len() + 1 {
                if let Some(i) = (0..args.len()).rev().find(|i| fits(Some(*i), None)) {
                    v.push(Fix::suggested(format!("remove argument {}", i + 1), remove(i, i)));
                }
            }
            v.push(Fix::suggested("remove the extra arguments", remove(want.len(), args.len() - 1)));
        } else {
            // Something in scope with the parameter's own name and type is most likely what was forgotten.
            let value = |i: usize| {
                let named = names.get(i).filter(|n| Self::lookup(env, n).is_some_and(|t| compat(&t, &want[i])));
                named.cloned().unwrap_or_else(|| "todo()".into())
            };
            let gap = if args.len() + 1 == want.len() { (0..want.len()).rev().find(|i| fits(None, Some(*i))) } else { None };
            let edit = match gap {
                Some(i) if i < args.len() => Edit::insert(args[i].span.start, format!("{}, ", value(i))),
                _ => {
                    let missing = (args.len()..want.len()).map(value).collect::<Vec<_>>().join(", ");
                    match args.last() {
                        Some(a) => Edit::insert(a.span.end, format!(", {}", missing)),
                        None => Edit::replace(Span::new(callee.end, e.span.end), format!("({})", missing)),
                    }
                }
            };
            v.push(Fix::suggested("add what is missing", vec![edit]));
        }
        v.push(hole(e.span));
        v
    }

    // ---- E0206: fields ----

    /// The name of the field that has value `v`, which is where an error about the name belongs.
    pub(super) fn field_name(&self, name: &str, v: &Expr) -> Span {
        let at = self.src[..v.span.start].rfind(name).unwrap_or(v.span.start);
        Span::new(at, at + name.len())
    }
    pub(super) fn unknown_field(&self, r: &str, fields: &[(String, Expr)], i: usize) -> Vec<Fix> {
        let name = self.field_name(&fields[i].0, &fields[i].1);
        let given: HashSet<&str> = fields.iter().map(|f| f.0.as_str()).collect();
        let free: Vec<&str> = self.records[r].iter().map(|f| f.0.as_str()).filter(|f| !given.contains(f)).collect();
        self.work.set(self.work.get() + 2 * (given.len() + self.records[r].len()));
        let mut v = renames(name, self.near(&fields[i].0, free.iter().copied()));
        if let ([one], true) = (free.as_slice(), v.is_empty()) {
            v.extend(renames(name, [*one]));
        }
        v.extend(self.drop_field(fields, i));
        if v.is_empty() {
            v.extend(renames(name, self.records[r].iter().map(|f| f.0.as_str()).take(1)));
        }
        v
    }
    /// Removes field `i` of a record literal, unless it is the only one.
    pub(super) fn drop_field(&self, fields: &[(String, Expr)], i: usize) -> Option<Fix> {
        let start = |i: usize| self.field_name(&fields[i].0, &fields[i].1).start;
        let span = match i {
            0 if fields.len() > 1 => Span::new(start(0), start(1)),
            0 => return None,
            _ => Span::new(fields[i - 1].1.span.end, fields[i].1.span.end),
        };
        Some(Fix::suggested("remove the field", vec![Edit::delete(span)]))
    }
    /// Adds every missing field at once, taken from a variable of the same type if there is exactly one.
    pub(super) fn missing_fields(&self, r: &str, fields: &[(String, Expr)], env: &[(String, Ty)]) -> Vec<Fix> {
        let Some((_, last)) = fields.last() else { return vec![] };
        let whole: Vec<&str> = env.iter().filter(|(_, t)| *t == Ty::Named(r.to_string())).map(|(k, _)| k.as_str()).collect();
        let mut filled = String::new();
        for (k, t) in self.records[r].iter().filter(|(k, _)| !fields.iter().any(|(f, _)| f == k)) {
            let value = match whole.as_slice() {
                [one] => format!("{}.{}", one, k),
                _ if Self::lookup(env, k).is_some_and(|x| compat(&x, t)) => k.clone(),
                _ => "todo()".into(),
            };
            filled.push_str(&format!(", {}: {}", k, value));
        }
        vec![Fix::suggested("add the missing fields", vec![Edit::insert(last.span.end, filled)])]
    }
    /// `x.name`, where `x` has no such field.
    pub(super) fn no_field(&self, e: &Expr, base: &Expr, bt: &Ty, name: &str, cx: &FnCx) -> Vec<Fix> {
        let (span, gap) = (Span::new(e.span.end - name.len(), e.span.end), Span::new(base.span.end, e.span.end));
        let mut v = vec![];
        let has = |t: &Ty| matches!(t, Ty::Named(n) if self.records.get(n).is_some_and(|fs| fs.iter().any(|(k, _)| k == name)));
        match bt {
            Ty::Named(n) if self.records.contains_key(n) => v.extend(renames(span, self.near(name, self.records[n].iter().map(|f| f.0.as_str())))),
            Ty::Option(t) if has(t) => {
                let after = format!(" {{ Some(x) => x.{}, None => todo() }})", name);
                v.push(Fix::suggested("take the value out with a `match`", vec![Edit::insert(e.span.start, "(match "), Edit::replace(gap, after)]));
            }
            Ty::Result(t, err) if has(t) => {
                if self.can_try(err, cx) {
                    v.push(Fix::suggested("take the value out with `?`", vec![Edit::insert(base.span.end, "?")]));
                }
                let after = format!(" {{ Ok(x) => x.{}, Err(_) => todo() }})", name);
                v.push(Fix::suggested("take the value out with a `match`", vec![Edit::insert(e.span.start, "(match "), Edit::replace(gap, after)]));
            }
            Ty::List(_) | Ty::Text if matches!(name, "len" | "length" | "size" | "count") => {
                let f = if *bt == Ty::Text { "text.len" } else { "list.len" };
                v.push(Fix::suggested(format!("call `{}`", f), vec![Edit::insert(e.span.start, format!("{}(", f)), Edit::replace(gap, ")")]));
            }
            _ => {}
        }
        if let Ty::Named(n) = bt {
            for (f, _) in self.records.get(n).into_iter().flatten() {
                v.extend(renames(span, [f.as_str()]));
            }
        }
        v.truncate(6);
        v.push(hole(e.span));
        v
    }

    // ---- E0207: duplicates ----

    /// Gives the second definition another name. Uses keep meaning the first one.
    pub(super) fn rename(&self, name: &str, span: Span) -> Fix {
        let other = if name.starts_with(|c: char| c.is_ascii_uppercase()) { camel(&self.fresh(name)) } else { self.fresh(name) };
        Fix::suggested(format!("rename this one to `{}`", other), vec![Edit::replace(Span::new(span.start, span.start + name.len()), other)])
    }
    pub(super) fn duplicate_fn(&self, f: &FnDecl) -> Vec<Fix> {
        let start = self.src[..f.name_span.start].rfind("fn").unwrap_or(f.name_span.start);
        let whole = |f: &FnDecl| self.slice(Span::new(f.name_span.start, f.body.span.end)).to_string();
        let remove = vec![self.cut(Span::new(start, f.body.span.end))];
        let rename = self.rename(&f.name, f.name_span);
        match self.fns.get(&f.name) {
            Some(first) if whole(first) == whole(f) && f.doc.is_empty() => vec![Fix::safe("remove the second copy", remove)],
            // A fn that shadows a built-in is never the one that is called.
            None if f.doc.is_empty() && !HOST_NS.contains(&f.name.as_str()) => vec![Fix::suggested("remove it: the built-in does this", remove), rename],
            _ => vec![rename],
        }
    }
    pub(super) fn duplicate_state(&self, m: &Machine, s: &str, span: Span) -> Vec<Fix> {
        let i = m.states.iter().position(|x| x.1 == span).unwrap();
        if m.states[..i].iter().any(|x| x.0 == s) {
            return vec![Fix::safe("remove the repeated state", vec![unlist(&m.states, i)])];
        }
        // Some other type has the name. This machine's lines mean this machine's state.
        let name = camel(&self.fresh(s));
        let ends = m.trans.iter().flat_map(|t| [&t.from, &t.to]).chain(m.nevers.iter().flat_map(|n| [&n.from, &n.to]));
        let all = m.states.iter().chain([&m.initial]).chain(&m.finals).chain(ends).filter(|x| x.0 == s);
        vec![Fix::suggested(format!("rename it to `{}`", name), all.map(|x| Edit::replace(x.1, name.clone())).collect())]
    }
    pub(super) fn duplicate_test(&self, t: &Test) -> Vec<Fix> {
        let quote = self.src[t.span.start..].find('"').map_or(t.span.start, |i| t.span.start + i + 1 + self.escaped(&t.name));
        let name = self.numbered(&t.name, " ", |n| self.src.contains(&format!("\"{}\"", n)));
        vec![Fix::safe("number this one", vec![Edit::insert(quote, name[t.name.len()..].to_string())])]
    }
    /// How long a string is in the source, where some characters are escaped.
    fn escaped(&self, s: &str) -> usize {
        s.len() + s.matches(['"', '\\', '\n', '\t']).count()
    }

    // ---- E0208: `?` ----

    pub(super) fn bad_try(&self, e: &Expr, inner: &Expr, ok: Option<&Ty>, f: Option<&FnDecl>, ret: Option<&Ty>) -> Vec<Fix> {
        let mark = Span::new(e.span.end - 1, e.span.end);
        let mut v = vec![];
        match ok {
            // Not a `Result` at all.
            None => v.push(Fix::suggested("remove the `?`", vec![Edit::delete(mark)])),
            Some(_) => {
                if let (Some(f), Some(ret)) = (f, ret) {
                    if !matches!(ret, Ty::Result(..)) {
                        let last = tail(&f.body);
                        let mut edits = vec![Edit::insert(f.ret.span.start, "Result<"), Edit::insert(f.ret.span.end, ", Text>")];
                        // `Ok(f()?)` says no more than `f()`.
                        if last.span == e.span {
                            edits.push(Edit::delete(mark));
                        } else {
                            edits.extend([Edit::insert(last.span.start, "Ok("), Edit::insert(last.span.end, ")")]);
                        }
                        v.push(Fix::suggested("make the fn return a `Result`", edits));
                    }
                }
                let arms = " { Ok(x) => x, Err(_) => todo() })";
                v.push(Fix::suggested("handle the `Err` here", vec![Edit::insert(inner.span.start, "(match "), Edit::replace(mark, arms)]));
            }
        }
        v.push(hole(e.span));
        v
    }
    pub(super) fn option_try(&self, e: &Expr, inner: &Expr) -> Fix {
        let mark = Span::new(e.span.end - 1, e.span.end);
        let arms = " { Some(x) => x, None => todo() })";
        Fix::suggested("handle the `None` here", vec![Edit::insert(inner.span.start, "(match "), Edit::replace(mark, arms)])
    }

    // ---- E0209: patterns ----

    pub(super) fn pattern_arity(&self, name: &str, binds: &[String], want: usize, span: Span) -> Vec<Fix> {
        let mut b: Vec<&str> = binds.iter().map(String::as_str).take(want).collect();
        b.resize(want, "_");
        let text = if want == 0 { name.to_string() } else { format!("{}({})", name, b.join(", ")) };
        vec![Fix::suggested(format!("write `{}`", text), vec![Edit::replace(span, text)])]
    }
    pub(super) fn wrong_pattern(&self, name: &str, span: Span, variants: &[(String, Vec<Ty>)], arms: &[Arm], i: usize) -> Vec<Fix> {
        let taken = |v: &str| arms.iter().any(|a| matches!(&a.pat, Pattern::Ctor(n, ..) if n == v));
        let free: Vec<&str> = variants.iter().map(|(v, _)| v.as_str()).filter(|v| !taken(v)).collect();
        let at = Span::new(span.start, span.start + name.len());
        let mut v = renames(at, self.near(name, free.iter().copied()));
        if v.is_empty() {
            v.extend(renames(at, free.first().copied()));
        }
        if arms.len() > 1 {
            let arm = match i {
                0 => Span::new(arms[0].pat.span().start, arms[1].pat.span().start),
                _ => Span::new(arms[i - 1].body.span.end, arms[i].body.span.end),
            };
            v.push(Fix::suggested("remove the arm", vec![Edit::delete(arm)]));
        }
        v.push(Fix::suggested("write `_`", vec![Edit::replace(span, "_")]));
        v
    }

    // ---- E03xx and E06xx: effects ----

    /// Adds effects to a signature.
    pub(super) fn declare(&self, f: &FnDecl, effects: &[&str]) -> Edit {
        let names = effects.join(", ");
        match &f.uses {
            None => Edit::insert(f.ret.span.end, format!(" uses {{{}}}", names)),
            Some(u) if u.effects.is_empty() => Edit::insert(u.span.end - 1, names),
            Some(u) => Edit::insert(u.span.end - 1, format!(", {}", names)),
        }
    }
    /// Takes one effect out of a `uses` clause, and the clause with the last one.
    fn undeclare(&self, u: &Uses, i: usize) -> Edit {
        if u.effects.len() == 1 {
            self.cut(u.span)
        } else {
            unlist(&u.effects, i)
        }
    }
    /// Declares effects on `f`, and on the callers that would then be the ones to lack them.
    pub(super) fn declare_all(&self, f: &FnDecl, effects: &[&str], graph: &Graph) -> Fix {
        let mut lacking: Vec<(&FnDecl, Vec<&str>)> = vec![(f, effects.to_vec())];
        let mut seen = HashSet::from([f.name.as_str()]);
        let callers = self.callers.get_or_init(|| {
            let mut callers: HashMap<&str, Vec<&FnDecl>> = HashMap::new();
            for g in &self.fn_order {
                graph[&g.name].0.iter().for_each(|c| callers.entry(self.fns[c].name.as_str()).or_default().push(g));
            }
            callers
        });
        let mut next = 0;
        while let Some((callee, gained)) = lacking.get(next).cloned() {
            next += 1;
            for g in callers.get(callee.name.as_str()).into_iter().flatten() {
                let declared = &graph[&g.name].2;
                let needs: Vec<&str> = gained.iter().copied().filter(|e| !declared.contains(*e) && self.blocking(&g.name, e).is_none()).collect();
                if !needs.is_empty() && seen.insert(&g.name) {
                    lacking.push((g, needs));
                }
            }
        }
        self.work.set(self.work.get() + 64 * lacking.len());
        let what = if effects.len() == 1 { "effect" } else { "effects" };
        let whom = if lacking.len() == 1 { "" } else { " and its callers" };
        let named = match effects {
            [e] if !EFFECTS.contains(e) => format!(" `{}`", e),
            _ => String::new(),
        };
        Fix::safe(format!("declare the {}{} on `{}`{}", what, named, f.name, whom), lacking.iter().map(|(g, e)| self.declare(g, e)).collect())
    }
    pub(super) fn unknown_effect(&self, u: &Uses, i: usize) -> Vec<Fix> {
        let (name, span) = (&u.effects[i].0, u.effects[i].1);
        let listed = |e: &str| u.effects.iter().any(|(n, _)| n == e);
        let mut v: Vec<Fix> = renames(span, effect_alias(name).into_iter().chain(self.near(name, self.effects.iter().copied())).filter(|e| !listed(e)));
        v.push(Fix::suggested("remove it", vec![self.undeclare(u, i)]));
        v
    }
    pub(super) fn rule_effect(&self, r: &Rule) -> Vec<Fix> {
        let guess = effect_alias(&r.effect.0).into_iter().chain(self.near(&r.effect.0, self.effects.iter().copied()));
        let mut names: Vec<&str> = guess.chain(self.effects.iter().copied()).collect();
        let mut seen = BTreeSet::new();
        names.retain(|n| seen.insert(*n));
        renames(r.effect.1, names)
    }
    /// `f` may not have effect `e`: take out the calls that bring it in. The rule is the spec, so it stays.
    pub(super) fn forbidden(&self, f: &FnDecl, e: &str, calls: &[Span]) -> Vec<Fix> {
        // An extern's effects are all that is known of it, so they are not for dropping.
        if self.externs.contains(f.name.as_str()) {
            return vec![self.rename(&f.name, f.name_span)];
        }
        let (mut edits, mut holes): (Vec<Edit>, bool) = (vec![], false);
        for c in calls {
            // A call in the arguments of another goes with it.
            if calls.iter().any(|d| d != c && d.start <= c.start && c.end <= d.end) {
                continue;
            }
            let statement = self.src[..c.start].trim_end().ends_with(['{', ';', '}']) && self.src[c.end..].starts_with(';');
            holes |= !statement;
            edits.push(if statement { self.cut(Span::new(c.start, c.end + 1)) } else { Edit::replace(*c, "todo()") });
        }
        if let Some((u, i)) = f.uses.as_ref().and_then(|u| Some((u, u.effects.iter().position(|(n, _)| n == e)?))) {
            edits.push(self.undeclare(u, i));
        }
        match calls {
            [] => vec![Fix::safe(format!("stop declaring `{}`: nothing here uses it", e), edits)],
            _ if holes => vec![Fix::suggested("leave a hole for each call that brings it in, and pass what they gave as a parameter", edits)],
            _ => vec![Fix::suggested("remove each call that brings it in", edits)],
        }
    }

    pub(super) fn duplicate_effect(&self, d: &EffectDecl) -> Vec<Fix> {
        let remove = vec![self.cut(d.span)];
        if d.doc.is_empty() {
            vec![Fix::safe("remove this declaration", remove)]
        } else {
            vec![self.rename(&d.name, d.name_span)]
        }
    }
    pub(super) fn extern_doc(&self, f: &FnDecl) -> Vec<Fix> {
        let kw = self.src[..f.name_span.start].rfind("extern").unwrap_or(f.name_span.start);
        let line = self.src[..kw].rfind('\n').map_or(0, |i| i + 1);
        let indent: String = self.src[line..kw].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let doc = format!("{}/// Describe what the host does for `{}`.\n", indent, f.name);
        vec![Fix::suggested(format!("add a `///` doc above `{}`", f.name), vec![Edit::insert(line, doc)])]
    }
    pub(super) fn extern_effect(&self, f: &FnDecl) -> Vec<Fix> {
        // The effect most recently declared is the likeliest to be the one this is for.
        let e = self.effects.last().copied().filter(|e| !EFFECTS.contains(e)).unwrap_or("io");
        vec![Fix::suggested(format!("declare `uses {{{}}}`", e), vec![self.declare(f, &[e])])]
    }
    /// Entry `i` of a `using` clause is wrong: the name that was meant, or the clause without it.
    pub(super) fn bad_using(&self, u: &Using, i: usize) -> Vec<Fix> {
        let s = &u.swaps[i];
        let taken = |n: &str| u.swaps.iter().any(|p| p.target.0 == n);
        let mut v = if !self.externs.contains(s.target.0.as_str()) {
            renames(s.target.1, self.near(&s.target.0, self.externs.iter().copied().filter(|n| !taken(n))))
        } else if !self.fns.contains_key(&s.with.0) {
            renames(s.with.1, self.near(&s.with.0, self.fn_order.iter().map(|f| f.name.as_str()).filter(|n| !self.externs.contains(n))))
        } else {
            vec![]
        };
        let edit = if u.swaps.len() == 1 {
            self.cut(u.span)
        } else if i == 0 {
            Edit::delete(Span::new(s.target.1.start, u.swaps[1].target.1.start))
        } else {
            Edit::delete(Span::new(u.swaps[i - 1].with.1.end, s.with.1.end))
        };
        v.push(Fix::suggested("remove the replacement", vec![edit]));
        v
    }

    // ---- E04xx: contracts ----

    pub(super) fn drop_clause(&self, kw: &str, c: &Expr) -> Fix {
        let start = self.src[..c.span.start].rfind(kw).unwrap_or(c.span.start);
        Fix::suggested("remove the clause", vec![self.cut(Span::new(start, c.span.end))])
    }

    // ---- E05xx: machines ----

    fn add_line(&self, m: &Machine, line: String) -> Edit {
        let last = m.trans.last().map_or(m.finals[m.finals.len() - 1].1, |t| t.span);
        let start = m.trans.last().map_or(m.finals[0].1.start, |t| t.span.start);
        let from = self.src[..start].rfind('\n').map_or(0, |i| i + 1);
        let lead = &self.src[from..start];
        let indent = &lead[..lead.len() - lead.trim_start().len()];
        Edit::insert(last.end, if self.src[m.name_span.end..last.end].contains('\n') { format!("\n{}{}", indent, line) } else { format!(" {}", line) })
    }
    fn mark_final(&self, m: &Machine, s: &str) -> Edit {
        Edit::insert(m.finals.last().unwrap().1.end, format!(", {}", s))
    }
    /// A state other than `s` to be final instead: one with no way out, or else the last.
    fn way_out<'m>(&self, m: &'m Machine, places: &Places, s: &str) -> Option<&'m str> {
        let others = || m.states.iter().map(|x| x.0.as_str()).filter(|x| *x != s);
        let leaves = |x: &str| places[x].out().any(|t| t.to.0 != s);
        others().find(|x| !leaves(x)).or(others().next_back())
    }
    /// `root` is where the cut-off part of the machine starts: a way in there reaches the rest of it.
    pub(super) fn unreachable(&self, m: &Machine, places: &Places, s: &str, root: &str, from: Option<&str>) -> Vec<Fix> {
        let place = &places[s];
        let mentioned = !place.trans.is_empty() || place.last.is_some();
        let event = format!("to_{}", snake(root));
        let enter = from.map(|from| {
            let edits = vec![self.add_line(m, format!("on {}: {} -> {}", event, from, root))];
            Fix::suggested(format!("add a transition into `{}`", root), edits)
        });
        let (mut title, mut edits) = (format!("remove `{}`", s), vec![unlist(&m.states, place.listed.unwrap())]);
        if let Some(i) = place.last {
            // A machine has at least one final state.
            let other = if m.finals.len() == 1 { self.way_out(m, places, s) } else { None };
            edits.push(match other {
                Some(other) => {
                    title += &format!(" and make `{}` final", other);
                    Edit::replace(m.finals[0].1, other)
                }
                None => unlist(&m.finals, i),
            });
        }
        edits.extend(place.trans.iter().map(|t| t.span).chain(place.nevers.iter().map(|n| n.span)).map(|line| self.cut(line)));
        let remove = Fix::suggested(title, edits);
        match enter {
            Some(enter) if mentioned => vec![enter, remove],
            Some(enter) => vec![remove, enter],
            None => vec![remove],
        }
    }
    pub(super) fn stuck(&self, m: &Machine, places: &Places, s: &str) -> Vec<Fix> {
        let is_state = |f: &&(String, Span)| places[f.0.as_str()].listed.is_some();
        // A `final` that names no state was most likely meant for this one.
        let stray = m.finals.iter().find(|f| !is_state(f));
        let mut v = match stray {
            Some((_, span)) => renames(*span, [s]),
            None => vec![Fix::suggested("make it `final`", vec![self.mark_final(m, s)])],
        };
        if let Some((end, _)) = m.finals.iter().find(is_state) {
            let out = self.add_line(m, format!("on finish: {} -> {}", s, end));
            v.push(Fix::suggested(format!("add a transition to `{}`", end), vec![out]));
        }
        v
    }
    pub(super) fn leaves_final(&self, m: &Machine, places: &Places, t: &Trans) -> Vec<Fix> {
        let mut v = vec![Fix::suggested("remove the transition", vec![self.cut(t.span)])];
        if m.finals.len() > 1 {
            let i = places[t.from.0.as_str()].last.unwrap();
            v.push(Fix::suggested(format!("make `{}` not final", t.from.0), vec![unlist(&m.finals, i)]));
        } else if let Some(other) = self.way_out(m, places, &t.from.0).filter(|x| places[x].out().next().is_none()) {
            v.push(Fix::suggested(format!("make `{}` final instead", other), vec![Edit::replace(m.finals[0].1, other)]));
        } else {
            // It goes round for ever, so ending takes a state of its own.
            let end = free(END, |n| !self.variant_of.contains_key(n));
            let listed = Edit::insert(m.states[m.states.len() - 1].1.end, format!(", {}", end));
            let line = self.add_line(m, format!("on finish: {} -> {}", t.from.0, end));
            v.push(Fix::suggested("add a final state", vec![listed, Edit::replace(m.finals[0].1, end), line]));
        }
        v
    }
    pub(super) fn handled_twice(&self, places: &Places, t: &Trans) -> Vec<Fix> {
        let remove = vec![self.cut(t.span)];
        if places[t.from.0.as_str()].out().any(|u| u.span.start < t.span.start && u.event == t.event && u.to.0 == t.to.0) {
            return vec![Fix::safe("remove the repeated line", remove)];
        }
        let name = self.src[t.span.start..].find(&t.event).map_or(t.span.start, |i| t.span.start + i);
        vec![Fix::suggested("remove the second one", remove), self.rename(&t.event, Span::new(name, name + t.event.len()))]
    }
    /// The property is the spec, so it is the path that has to go.
    pub(super) fn never_broken(&self, m: &Machine, places: &Places, path: &[&Trans]) -> Vec<Fix> {
        let mut order = path.to_vec();
        // The first step or the last is likelier to be wrong than one in between.
        if path.len() > 2 {
            order.swap(1, path.len() - 1);
        }
        let without = |t: &Trans| {
            let (mut title, mut edits) = (format!("remove the transition `{}`", t.event), vec![self.cut(t.span)]);
            if places[t.from.0.as_str()].out().all(|u| u.span == t.span) && !m.finals.is_empty() {
                title += &format!(" and make `{}` final", t.from.0);
                edits.push(self.mark_final(m, &t.from.0));
            }
            Fix::suggested(title, edits)
        };
        order.into_iter().map(without).collect()
    }
    pub(super) fn unknown_state(&self, m: &Machine, places: &Places, s: &str, span: Span, line: Option<Span>) -> Vec<Fix> {
        let mut v = renames(span, self.near(s, m.states.iter().map(|x| x.0.as_str())));
        if m.finals.iter().any(|f| f.1 == span) {
            let ends = m.states.iter().map(|x| x.0.as_str()).filter(|x| places[x].last.is_none() && places[x].out().next().is_none());
            v.extend(renames(span, ends));
        }
        if !self.variant_of.contains_key(s) {
            v.push(Fix::suggested("add it to `states`", vec![Edit::insert(m.states.last().unwrap().1.end, format!(", {}", s))]));
        }
        v.extend(line.map(|l| Fix::suggested("remove the line", vec![self.cut(l)])));
        if v.is_empty() {
            v.extend(renames(span, [m.states[0].0.as_str()]));
        }
        v
    }
}
