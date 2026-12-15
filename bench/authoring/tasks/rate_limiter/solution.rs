pub fn refill(bucket: Bucket, now: i64) -> Bucket {
    if now < bucket.updated_at {
        return bucket;
    }
    let full = bucket.tokens + bucket.per_second * (now - bucket.updated_at);
    Bucket { tokens: full.min(bucket.capacity), updated_at: now, ..bucket }
}

pub fn take(bucket: Bucket, now: i64, cost: i64) -> Result<Bucket, i64> {
    let ready = refill(bucket, now);
    if ready.tokens >= cost {
        Ok(Bucket { tokens: ready.tokens - cost, ..ready })
    } else {
        Err((cost - ready.tokens + ready.per_second - 1) / ready.per_second)
    }
}
