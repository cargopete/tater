//! Parameters are rigid in a body. Only the callee's parameters are
//! instantiated, by position, with a fresh substitution at each call.
use super::*;

impl Ty {
    pub(super) fn subst(&self, args: &[Ty]) -> Ty {
        match self {
            Ty::Param(i, _) => args.get(*i).cloned().unwrap_or(Ty::Unknown),
            Ty::List(t) => Ty::List(Box::new(t.subst(args))),
            Ty::Option(t) => Ty::Option(Box::new(t.subst(args))),
            Ty::Result(t, e) => Ty::Result(Box::new(t.subst(args)), Box::new(e.subst(args))),
            Ty::Applied(n, ts) => Ty::Applied(n.clone(), ts.iter().map(|t| t.subst(args)).collect()),
            t => t.clone(),
        }
    }

    pub(super) fn infer(&self, actual: &Ty, args: &mut [Ty]) {
        match (self, actual) {
            (Ty::Param(i, _), t) if *i < args.len() && !matches!(t, Ty::Never) => {
                if compat(&args[*i], t) {
                    args[*i] = join(&args[*i], t);
                }
            }
            (Ty::List(x), Ty::List(y)) | (Ty::Option(x), Ty::Option(y)) => x.infer(y, args),
            (Ty::Result(x, e), Ty::Result(y, f)) => {
                x.infer(y, args);
                e.infer(f, args);
            }
            (Ty::Applied(n, x), Ty::Applied(m, y)) if n == m => {
                for (a, b) in x.iter().zip(y) {
                    a.infer(b, args);
                }
            }
            _ => {}
        }
    }

    pub(super) fn named(n: &str, args: Vec<Ty>) -> Ty {
        if args.is_empty() {
            Ty::Named(n.into())
        } else {
            Ty::Applied(n.into(), args)
        }
    }
}

impl Checker<'_> {
    pub(super) fn specialize(&mut self, name: &str, params: &[Ty], call: Call, bindings: &mut [Ty], infer: bool, cx: &FnCx) {
        if infer {
            for (p, t) in params.iter().zip(call.ts) {
                p.infer(t, bindings);
            }
        }
        let types = bindings.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        for (i, (p, t)) in params.iter().zip(call.ts).enumerate() {
            self.expect(t, &p.subst(bindings), &call.args[i], &format!("argument {} of `{name}<{types}>`", i + 1), cx);
        }
    }

    pub(super) fn scope(&mut self, params: &[(String, Span)], names: &BTreeMap<String, Span>) {
        self.scope.clear();
        for (n, s) in params {
            if names.contains_key(n) || self.scope.contains(n) {
                self.err("E0207", *s, format!("type parameter `{n}` shadows another type or parameter"), vec![self.rename(n, *s)]);
            }
            self.scope.push(n.clone());
        }
    }

    pub(super) fn bindings(&mut self, count: usize, types: &[TypeExpr], span: Span) -> Vec<Ty> {
        if types.is_empty() {
            return vec![Ty::Unknown; count];
        }
        if types.len() != count {
            let at = Span::new(span.end, self.src[types.last().unwrap().span.end..].find('>').unwrap_or(0) + types.last().unwrap().span.end + 1);
            self.err(
                "E0203",
                at,
                format!("expected {count} type argument(s), found {}", types.len()),
                vec![Fix::suggested("remove the type arguments", vec![Edit::delete(at)])],
            );
            return vec![Ty::Unknown; count];
        }
        let names = self.type_names();
        types.iter().map(|t| self.resolve(t, &names)).collect()
    }

    pub(super) fn instance(&self, n: &str) -> Ty {
        Ty::named(n, vec![Ty::Unknown; self.arities.get(n).copied().unwrap_or(0)])
    }
}
