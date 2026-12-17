//! Project rules beyond `forbid effect`: calls, types and the order of calls (E0603 to E0606).
//! A rule is a lesson turned into a check, so each violation names the rule and the path that breaks it.

use super::*;

/// The fns and host bindings a rule can name a call of.
fn arity(host: &str) -> usize {
    match host {
        "time.now" => 0,
        "net.post" | "list.get" | "list.push" => 2,
        _ => 1,
    }
}

/// Where a call reaches `target`: the names it goes through, ending with `target`. `None` if it does not.
fn path_to(sites: &BTreeMap<&str, Vec<CallSite>>, c: &CallSite, target: &str, seen: &mut BTreeSet<String>) -> Option<Vec<String>> {
    path_around(sites, c, target, None, seen)
}

/// Like `path_to`, but a call of `allowed` is the way out that a rule gives, so it is not looked into.
fn path_around(sites: &BTreeMap<&str, Vec<CallSite>>, c: &CallSite, target: &str, allowed: Option<&str>, seen: &mut BTreeSet<String>) -> Option<Vec<String>> {
    if c.callee == target {
        return Some(vec![c.callee.clone()]);
    }
    if Some(c.callee.as_str()) == allowed || !c.user || !seen.insert(c.callee.clone()) {
        return None;
    }
    for next in sites.get(c.callee.as_str()).into_iter().flatten() {
        if let Some(mut rest) = path_around(sites, next, target, allowed, seen) {
            rest.insert(0, c.callee.clone());
            return Some(rest);
        }
    }
    None
}

fn how(path: &[String]) -> String {
    let via = path.iter().map(|p| format!("`{}`", p)).collect::<Vec<_>>().join(" -> ");
    if path.len() == 1 {
        format!("directly, via {}", via)
    } else {
        format!("transitively, via {}", via)
    }
}

/// The statement that holds `at`, in the innermost block there is.
fn statement(e: &Expr, at: Span) -> Option<Span> {
    let inside = |s: Span| s.start <= at.start && at.end <= s.end;
    let kids: Vec<&Expr> = match &e.kind {
        ExprKind::Block(stmts, tail) => {
            let mut all: Vec<(Span, Vec<&Expr>)> = vec![];
            for s in stmts {
                match s {
                    Stmt::Let(_, _, x, span) => all.push((*span, vec![x])),
                    Stmt::Expr(x) => all.push((x.span, vec![x])),
                }
            }
            all.push((tail.span, vec![tail]));
            for (span, xs) in all {
                if inside(span) {
                    return xs.iter().find_map(|x| statement(x, at)).or(Some(span));
                }
            }
            return None;
        }
        ExprKind::Record(_, fs) => fs.iter().map(|f| &f.1).collect(),
        ExprKind::Field(x, _) | ExprKind::Try(x) | ExprKind::Unary(_, x) => vec![x],
        ExprKind::Call(f, args) => std::iter::once(&**f).chain(args.iter()).collect(),
        ExprKind::Binary(_, a, b) => vec![a, b],
        ExprKind::If(c, a, b) => vec![c, a, b],
        ExprKind::Match(x, arms) => std::iter::once(&**x).chain(arms.iter().map(|a| &a.body)).collect(),
        ExprKind::List(xs) => xs.iter().collect(),
        _ => vec![],
    };
    kids.into_iter().filter(|k| inside(k.span)).find_map(|k| statement(k, at))
}

fn mentions(t: &TypeExpr, name: &str, out: &mut Vec<Span>) {
    if t.name == name {
        out.push(Span::new(t.span.start, t.span.start + name.len()));
    }
    t.args.iter().for_each(|a| mentions(a, name, out));
}

impl<'a> Checker<'a> {
    fn known_call(&self, name: &str) -> bool {
        self.fns.contains_key(name) || HOST.contains(&name)
    }

    fn known_type(&self, name: &str) -> bool {
        ["Int", "Bool", "Text", "Unit", "Option", "Result", "List"].contains(&name)
            || self.records.contains_key(name)
            || self.sums.contains_key(name)
            || self.machines.contains_key(name)
    }

    /// A name in a rule that nothing in the file has, with the names it may have meant.
    fn unknown_in_rule(&mut self, r: &Rule, what: &str, name: &(String, Span), types: bool) -> bool {
        let known = if types { self.known_type(&name.0) } else { self.known_call(&name.0) };
        if known {
            return false;
        }
        let near: Vec<String> = if types {
            let all: Vec<&str> = self.records.keys().chain(self.sums.keys()).chain(self.machines.keys()).map(|s| s.as_str()).collect();
            self.near(&name.0, all.into_iter().chain(["Int", "Bool", "Text", "Unit", "Option", "Result", "List"])).into_iter().map(String::from).collect()
        } else {
            let all: Vec<&str> = self.fn_order.iter().map(|f| f.name.as_str()).chain(HOST.iter().copied()).collect();
            self.near(&name.0, all).into_iter().map(String::from).collect()
        };
        let mut fixes: Vec<Fix> = near.iter().take(2).map(|n| Fix::suggested(format!("write `{}`", n), vec![Edit::replace(name.1, n.clone())])).collect();
        fixes.push(Fix::suggested("remove the rule: what it was about is gone", vec![crate::repair::cut(self.src, r.span)]));
        let msg = format!("rule \"{}\" names {} `{}`, which this file does not have", r.name, what, name.0);
        self.err("E0606", name.1, msg, fixes);
        true
    }

    /// Rules other than `forbid effect`, which `run` handles together with the effects.
    pub(super) fn check_rule(&mut self, r: &'a Rule, sites: &BTreeMap<&str, Vec<CallSite>>) {
        let matching: Vec<&'a FnDecl> = self.fn_order.iter().copied().filter(|f| glob_match(&r.glob, &f.name)).collect();
        match &r.kind {
            RuleKind::Effect(_) => {}
            RuleKind::Call { callee, instead } => {
                let mut bad = self.unknown_in_rule(r, "the call", callee, false);
                if let Some(i) = instead {
                    bad |= self.unknown_in_rule(r, "the call", i, false);
                }
                if bad {
                    return;
                }
                for f in matching {
                    let mut hits: Vec<(&CallSite, Vec<String>)> = vec![];
                    for c in &sites[f.name.as_str()] {
                        if let Some(p) = path_around(sites, c, &callee.0, instead.as_ref().map(|i| i.0.as_str()), &mut BTreeSet::new()) {
                            hits.push((c, p));
                        }
                    }
                    let Some((first, path)) = hits.first() else { continue };
                    let msg = format!(
                        "fn `{}` calls `{}` ({}), but rule \"{}\" forbids calling `{}` in \"{}\"",
                        f.name,
                        callee.0,
                        how(path),
                        r.name,
                        callee.0,
                        r.glob
                    );
                    let mut fixes = vec![];
                    if let Some(i) = instead {
                        let direct: Vec<Edit> =
                            hits.iter().filter(|(c, _)| c.callee == callee.0).map(|(c, _)| Edit::replace(self.callee_span(c.span), i.0.clone())).collect();
                        if !direct.is_empty() {
                            fixes.push(Fix::suggested(format!("call `{}` instead", i.0), direct));
                        }
                    }
                    let spans: Vec<Span> = hits.iter().map(|(c, _)| c.span).collect();
                    let (edits, holes) = self.drop_calls(&spans);
                    let title = if holes { "leave a hole for each call, and pass what it gave as a parameter" } else { "remove each call" };
                    fixes.push(Fix::suggested(title, edits));
                    let d = Diag::error("E0603", first.span, msg, fixes);
                    self.diags.push(d.note(format!("rule \"{}\" is declared here", r.name), r.span));
                }
            }
            RuleKind::Type { ty, instead } => {
                let mut bad = self.unknown_in_rule(r, "the type", ty, true);
                bad |= self.unknown_in_rule(r, "the type", instead, true);
                if bad {
                    return;
                }
                for f in matching {
                    let places =
                        f.params.iter().map(|p| (format!("parameter `{}`", p.name), &p.ty)).chain(std::iter::once(("the return type".to_string(), &f.ret)));
                    for (what, t) in places {
                        let mut at = vec![];
                        mentions(t, &ty.0, &mut at);
                        for span in at {
                            let msg = format!(
                                "fn `{}` has `{}` in {}, but rule \"{}\" forbids `{}` in \"{}\"; use `{}`",
                                f.name, ty.0, what, r.name, ty.0, r.glob, instead.0
                            );
                            let fix = Fix::suggested(format!("write `{}`", instead.0), vec![Edit::replace(span, instead.0.clone())]);
                            let d = Diag::error("E0604", span, msg, vec![fix]);
                            self.diags.push(d.note(format!("rule \"{}\" is declared here", r.name), r.span));
                        }
                    }
                }
            }
            RuleKind::Order { first, then } => {
                let mut bad = self.unknown_in_rule(r, "the call", first, false);
                bad |= self.unknown_in_rule(r, "the call", then, false);
                if bad {
                    return;
                }
                for f in matching.into_iter().filter(|f| f.name != first.0 && f.name != then.0) {
                    for c in &sites[f.name.as_str()] {
                        if path_to(sites, c, &first.0, &mut BTreeSet::new()).is_some() {
                            break;
                        }
                        let Some(path) = path_to(sites, c, &then.0, &mut BTreeSet::new()) else { continue };
                        let msg = format!(
                            "fn `{}` calls `{}` ({}) with no call that leads to `{}` before it, but rule \"{}\" requires one in \"{}\"",
                            f.name,
                            then.0,
                            how(&path),
                            first.0,
                            r.name,
                            r.glob
                        );
                        let n = self.fns.get(first.0.as_str()).map_or_else(|| arity(&first.0), |g| g.params.len());
                        let args = vec!["todo()"; n].join(", ");
                        let at = statement(&f.body, c.span).map_or(c.span.start, |s| s.start);
                        let line = self.src[..at].rfind('\n').map_or(0, |i| i + 1);
                        let lead = &self.src[line..at];
                        let sep = if lead.trim().is_empty() { format!("\n{}", lead) } else { " ".to_string() };
                        let fix = Fix::suggested(format!("call `{}` first", first.0), vec![Edit::insert(at, format!("{}({});{}", first.0, args, sep))]);
                        let d = Diag::error("E0605", c.span, msg, vec![fix]);
                        self.diags.push(d.note(format!("rule \"{}\" is declared here", r.name), r.span));
                        break;
                    }
                }
            }
        }
    }

    /// All that stands before the `(` of a call.
    fn callee_span(&self, call: Span) -> Span {
        let end = self.src[call.start..call.end].find('(').map_or(call.end, |i| call.start + i);
        Span::new(call.start, call.start + self.src[call.start..end].trim_end().len())
    }
}
