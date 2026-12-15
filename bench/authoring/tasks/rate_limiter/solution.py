def refill(bucket: Bucket, now: int) -> Bucket:
    if now < bucket.updated_at:
        return bucket
    full = bucket.tokens + bucket.per_second * (now - bucket.updated_at)
    return Bucket(min(full, bucket.capacity), bucket.capacity, bucket.per_second, now)


def take(bucket: Bucket, now: int, cost: int) -> Result[Bucket, int]:
    ready = refill(bucket, now)
    if ready.tokens >= cost:
        return Ok(Bucket(ready.tokens - cost, ready.capacity, ready.per_second, ready.updated_at))
    return Err((cost - ready.tokens + ready.per_second - 1) // ready.per_second)
