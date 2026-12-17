use super::*;

fn list(t: Ty) -> Ty {
    Ty::List(Box::new(t))
}
fn set(t: Ty) -> Ty {
    Ty::Set(Box::new(t))
}
fn pair(k: Ty, v: Ty) -> Ty {
    Ty::Pair(Box::new(k), Box::new(v))
}
fn map(k: Ty, v: Ty) -> Ty {
    Ty::Map(Box::new(k), Box::new(v))
}

impl Checker<'_> {
    pub(super) fn map_key(&mut self, k: &Ty, span: Span, fix: Fix) {
        if !matches!(k, Ty::Int | Ty::Text | Ty::Unknown | Ty::Never) {
            self.err("E0201", span, format!("map keys must be Int or Text, found `{k}`"), vec![fix]);
        }
    }

    pub(super) fn collection(&mut self, e: &Expr, callee: &Expr, name: &str, args: &[Expr], env: &mut Env, cx: &mut FnCx) -> Ty {
        use Ty::{Bool, Int, Text, Unknown as U};
        let l = list(U);
        let m = map(U, U);
        let s = set(U);
        let want = match name {
            "map.empty" | "set.empty" => vec![],
            "list.range" => vec![Int, Int],
            "list.slice" => vec![l, Int, Int],
            "list.set" => vec![l, Int, U],
            "list.take" | "list.drop" => vec![l, Int],
            "list.concat" | "list.zip" => vec![l.clone(), l],
            "list.contains" | "list.index_of" => vec![l, U],
            "list.sort_by_key" => vec![l, Text],
            "list.flatten" => vec![list(l)],
            "list.sum" => vec![list(Int)],
            "map.from_list" => vec![list(pair(U, U))],
            "map.put" => vec![m, U, U],
            "map.remove" | "map.has" | "map.get" => vec![m, U],
            "map.merge" => vec![m.clone(), m],
            "set.add" | "set.remove" | "set.has" => vec![s, U],
            "set.union" | "set.intersect" | "set.difference" => vec![s.clone(), s],
            "set.to_list" => vec![s],
            n if n.starts_with("map.") => vec![m],
            _ => vec![l],
        };
        let ts = self.args(e, callee, name, args, &want, &[], env, cx);
        if ts.len() != want.len() {
            return U;
        }
        let unify = |this: &mut Self, t: &Ty, i: usize| {
            this.expect(&ts[i], t, &args[i], name, cx);
            join(t, &ts[i])
        };
        let element = |t: &Ty| match t {
            Ty::List(x) | Ty::Set(x) => (**x).clone(),
            _ => U,
        };
        let el = ts.first().map(element).unwrap_or(U);
        let option = |t| Ty::Option(Box::new(t));
        match name {
            "list.range" => list(Int),
            "list.sum" | "map.len" => Int,
            "list.concat" | "map.merge" | "set.union" | "set.intersect" | "set.difference" => unify(self, &ts[0], 1),
            "list.contains" | "list.index_of" | "set.has" => {
                unify(self, &el, 1);
                if name == "list.index_of" {
                    option(Int)
                } else {
                    Bool
                }
            }
            "list.set" => list(unify(self, &el, 2)),
            "list.flatten" => list(element(&el)),
            "list.zip" => list(pair(el, element(&ts[1]))),
            "list.enumerate" => list(pair(Int, el)),
            "list.sort" | "list.min" | "list.max" | "list.sort_by_key" => {
                let key = if name == "list.sort_by_key" {
                    match (&el, &args[1].kind) {
                        (Ty::Named(r), ExprKind::Str(field)) => self.records.get(r).and_then(|fs| fs.iter().find(|(k, _)| k == field)).map(|(_, t)| t.clone()),
                        (Ty::Unknown | Ty::Never, ExprKind::Str(_)) => Some(U),
                        _ => None,
                    }
                    .unwrap_or_else(|| {
                        self.err("E0206", args[1].span, "sort_by_key requires a string literal naming a record field", vec![hole(e.span)]);
                        U
                    })
                } else {
                    el.clone()
                };
                if !matches!(key, Int | Text | Bool | U | Ty::Never) {
                    self.err("E0201", e.span, format!("`{name}` requires Int, Text or Bool ordering, found `{key}`"), vec![hole(e.span)]);
                }
                if matches!(name, "list.min" | "list.max") {
                    option(el)
                } else {
                    list(el)
                }
            }
            "set.empty" => set(U),
            "set.add" | "set.remove" => set(unify(self, &el, 1)),
            "set.to_list" => list(el),
            "map.empty" => map(U, U),
            "map.from_list" => match el {
                Ty::Pair(k, v) => {
                    self.map_key(&k, e.span, hole(e.span));
                    Ty::Map(k, v)
                }
                _ => map(U, U),
            },
            "map.keys" | "map.values" | "map.to_list" | "map.get" | "map.has" | "map.put" | "map.remove" => {
                let (k, v) = match &ts[0] {
                    Ty::Map(k, v) => ((**k).clone(), (**v).clone()),
                    _ => (U, U),
                };
                let k = if ts.len() > 1 {
                    self.map_key(&ts[1], args[1].span, hole(args[1].span));
                    unify(self, &k, 1)
                } else {
                    k
                };
                match name {
                    "map.keys" => list(k),
                    "map.values" => list(v),
                    "map.to_list" => list(pair(k, v)),
                    "map.get" => option(v),
                    "map.has" => Bool,
                    "map.put" => map(k, unify(self, &v, 2)),
                    _ => map(k, v),
                }
            }
            _ => list(el),
        }
    }
}
