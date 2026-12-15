pub fn total(xs: Vec<i64>) -> i64 {
    xs.iter().sum()
}

pub fn largest(xs: Vec<i64>) -> Option<i64> {
    xs.into_iter().max()
}

pub fn average(xs: Vec<i64>) -> Option<i64> {
    let count = xs.len() as i64;
    if count == 0 { None } else { Some(total(xs) / count) }
}
