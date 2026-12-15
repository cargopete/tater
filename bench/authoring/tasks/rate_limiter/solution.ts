export function refill(bucket: Bucket, now: number): Bucket {
  if (now < bucket.updatedAt) return bucket;
  const full = bucket.tokens + bucket.perSecond * (now - bucket.updatedAt);
  return { ...bucket, tokens: Math.min(full, bucket.capacity), updatedAt: now };
}

export function take(bucket: Bucket, now: number, cost: number): Result<Bucket, number> {
  const ready = refill(bucket, now);
  if (ready.tokens >= cost) return { ok: true, value: { ...ready, tokens: ready.tokens - cost } };
  return { ok: false, error: Math.ceil((cost - ready.tokens) / ready.perSecond) };
}
