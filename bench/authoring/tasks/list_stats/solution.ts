export function total(xs: number[]): number {
  return xs.reduce((sum, x) => sum + x, 0);
}

export function largest(xs: number[]): number | null {
  return xs.length === 0 ? null : Math.max(...xs);
}

export function average(xs: number[]): number | null {
  return xs.length === 0 ? null : Math.trunc(total(xs) / xs.length);
}
