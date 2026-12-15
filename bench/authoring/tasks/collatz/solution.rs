pub fn steps(n: i64) -> i64 {
    let (mut n, mut count) = (n, 0);
    while n != 1 {
        n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 };
        count += 1;
    }
    count
}

pub fn longest_start(limit: i64) -> i64 {
    // `max_by_key` keeps the last of equals, so walk down to keep the smallest.
    (1..=limit).rev().max_by_key(|&n| steps(n)).unwrap_or(1)
}
