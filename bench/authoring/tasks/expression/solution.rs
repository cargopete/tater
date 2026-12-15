pub fn evaluate(e: Expr) -> Result<i64, String> {
    Ok(match e {
        Expr::Num(value) => value,
        Expr::Add(left, right) => evaluate(*left)? + evaluate(*right)?,
        Expr::Mul(left, right) => evaluate(*left)? * evaluate(*right)?,
        Expr::Div(left, right) => {
            let (top, bottom) = (evaluate(*left)?, evaluate(*right)?);
            if bottom == 0 {
                return Err("division by zero".to_string());
            }
            top / bottom
        }
        Expr::Neg(inner) => -evaluate(*inner)?,
    })
}

pub fn depth(e: Expr) -> i64 {
    match e {
        Expr::Num(_) => 1,
        Expr::Add(left, right) | Expr::Mul(left, right) | Expr::Div(left, right) => 1 + depth(*left).max(depth(*right)),
        Expr::Neg(inner) => 1 + depth(*inner),
    }
}
