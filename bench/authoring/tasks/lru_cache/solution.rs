pub fn get(cache: Vec<Entry>, key: i64) -> Option<i64> {
    cache.iter().find(|entry| entry.key == key).map(|entry| entry.value)
}

pub fn touch(cache: Vec<Entry>, key: i64) -> Vec<Entry> {
    let (hit, mut rest): (Vec<Entry>, Vec<Entry>) = cache.into_iter().partition(|entry| entry.key == key);
    rest.extend(hit);
    rest
}

pub fn put(cache: Vec<Entry>, capacity: i64, key: i64, value: i64) -> Vec<Entry> {
    let mut cache = cache;
    cache.retain(|entry| entry.key != key);
    cache.push(Entry { key, value });
    let extra = cache.len().saturating_sub(capacity as usize);
    cache.split_off(extra)
}
