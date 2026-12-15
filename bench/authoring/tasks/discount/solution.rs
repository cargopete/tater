pub fn discounted(cents: i64, percent: i64) -> i64 {
    cents - cents * percent.clamp(0, 100) / 100
}
