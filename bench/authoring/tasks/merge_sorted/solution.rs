pub fn merge(xs: Vec<i64>, ys: Vec<i64>) -> Vec<i64> {
    let (mut xs, mut ys) = (xs.into_iter().peekable(), ys.into_iter().peekable());
    let mut out = vec![];
    while let (Some(x), Some(y)) = (xs.peek(), ys.peek()) {
        out.extend(if x <= y { xs.next() } else { ys.next() });
    }
    out.extend(xs);
    out.extend(ys);
    out
}

pub fn is_ascending(xs: Vec<i64>) -> bool {
    xs.windows(2).all(|pair| pair[0] <= pair[1])
}
