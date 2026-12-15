pub fn insertion_point(xs: Vec<i64>, target: i64) -> i64 {
    xs.partition_point(|&x| x < target) as i64
}

pub fn find(xs: Vec<i64>, target: i64) -> Option<i64> {
    xs.binary_search(&target).ok().map(|i| i as i64)
}
