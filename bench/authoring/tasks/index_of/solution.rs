pub fn first_index(xs: Vec<i64>, target: i64) -> Option<i64> {
    xs.iter().position(|&x| x == target).map(|i| i as i64)
}

pub fn last_index(xs: Vec<i64>, target: i64) -> Option<i64> {
    xs.iter().rposition(|&x| x == target).map(|i| i as i64)
}

pub fn count_of(xs: Vec<i64>, target: i64) -> i64 {
    xs.iter().filter(|&&x| x == target).count() as i64
}
