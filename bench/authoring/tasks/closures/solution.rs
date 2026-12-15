#[derive(Clone)]
enum Value {
    Number(i64),
    Closure(Term, Vec<Value>),
}

fn number(value: Value) -> Result<i64, EvalError> {
    match value {
        Value::Number(n) => Ok(n),
        Value::Closure(..) => Err(EvalError::NotANumber),
    }
}

/// `scope` ends with the argument of the innermost function.
fn run(term: &Term, scope: &[Value]) -> Result<Value, EvalError> {
    Ok(match term {
        Term::Lit(value) => Value::Number(*value),
        Term::Var(index) => scope.iter().rev().nth(*index as usize).cloned().ok_or(EvalError::Unbound(*index))?,
        Term::Lam(body) => Value::Closure((**body).clone(), scope.to_vec()),
        Term::App(callee, argument) => match run(callee, scope)? {
            Value::Number(_) => return Err(EvalError::NotAFunction),
            Value::Closure(body, mut inner) => {
                inner.push(run(argument, scope)?);
                run(&body, &inner)?
            }
        },
        Term::Sum(left, right) => Value::Number(number(run(left, scope)?)? + number(run(right, scope)?)?),
        Term::IfZero(condition, zero, other) => {
            let branch = if number(run(condition, scope)?)? == 0 { zero } else { other };
            run(branch, scope)?
        }
    })
}

pub fn evaluate(term: Term) -> Result<i64, EvalError> {
    number(run(&term, &[])?)
}
