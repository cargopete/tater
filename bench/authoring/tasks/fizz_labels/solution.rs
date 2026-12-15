pub fn label(n: i64) -> String {
    match (n % 3, n % 5) {
        (0, 0) => "fizzbuzz".to_string(),
        (0, _) => "fizz".to_string(),
        (_, 0) => "buzz".to_string(),
        _ => n.to_string(),
    }
}

pub fn labels(count: i64) -> Vec<String> {
    (1..=count).map(label).collect()
}
