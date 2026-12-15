use std::collections::HashMap;

type Bindings = HashMap<i64, Term>;

fn resolve(bindings: &Bindings, term: &Term) -> Term {
    match term {
        Term::Var(id) => bindings.get(id).map_or_else(|| term.clone(), |bound| resolve(bindings, bound)),
        Term::Fun(name, args) => Term::Fun(name.clone(), args.iter().map(|arg| resolve(bindings, arg)).collect()),
    }
}

fn solve(bindings: &mut Bindings, left: &Term, right: &Term) -> Result<(), UnifyError> {
    match (resolve(bindings, left), resolve(bindings, right)) {
        (Term::Var(a), Term::Var(b)) => {
            if a != b {
                bindings.insert(a.max(b), Term::Var(a.min(b)));
            }
        }
        (Term::Var(id), term) | (term, Term::Var(id)) => {
            if variables(term.clone()).contains(&id) {
                return Err(UnifyError::Occurs(id));
            }
            bindings.insert(id, term);
        }
        (Term::Fun(name, args), Term::Fun(other, others)) => {
            if name != other || args.len() != others.len() {
                return Err(UnifyError::Clash);
            }
            for (a, b) in args.iter().zip(&others) {
                solve(bindings, a, b)?;
            }
        }
    }
    Ok(())
}

pub fn unified(left: Term, right: Term) -> Result<Term, UnifyError> {
    let mut bindings = Bindings::new();
    solve(&mut bindings, &left, &right)?;
    Ok(resolve(&bindings, &left))
}

pub fn variables(term: Term) -> Vec<i64> {
    match term {
        Term::Var(id) => vec![id],
        Term::Fun(_, args) => args.into_iter().flat_map(variables).fold(vec![], |mut seen, id| {
            if !seen.contains(&id) {
                seen.push(id);
            }
            seen
        }),
    }
}
