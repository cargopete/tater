export function get(cache: Entry[], key: number): number | null {
  return cache.find((entry) => entry.key === key)?.value ?? null;
}

export function touch(cache: Entry[], key: number): Entry[] {
  return [...cache.filter((entry) => entry.key !== key), ...cache.filter((entry) => entry.key === key)];
}

export function put(cache: Entry[], capacity: number, key: number, value: number): Entry[] {
  return [...cache.filter((entry) => entry.key !== key), { key, value }].slice(-capacity);
}
