pub fn ascending(xs: Vec<i64>) -> Vec<i64> {
    let mut xs = xs;
    xs.sort();
    xs
}

pub fn median(xs: Vec<i64>) -> Option<i64> {
    let sorted = ascending(xs);
    sorted.get(sorted.len().saturating_sub(1) / 2).copied()
}
