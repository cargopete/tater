pub fn add(a: i64, b: i64) -> i64 {
    a + b
}

pub fn join(a: String, b: String, sep: String) -> String {
    format!("{}{}{}", a, sep, b)
}

pub fn describe(n: i64) -> String {
    format!("answer {}", n)
}
