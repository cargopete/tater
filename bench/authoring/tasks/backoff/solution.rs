pub fn delays(base_ms: i64, factor: i64, cap_ms: i64, attempts: i64) -> Vec<i64> {
    let mut wait = base_ms.min(cap_ms);
    let mut out = vec![];
    for _ in 0..attempts {
        out.push(wait);
        wait = (wait * factor).min(cap_ms);
    }
    out
}

pub fn total_wait(waits: Vec<i64>) -> i64 {
    waits.iter().sum()
}
