export function ascending(xs: number[]): number[] {
  return [...xs].sort((a, b) => a - b);
}

export function median(xs: number[]): number | null {
  return xs.length === 0 ? null : ascending(xs)[Math.floor((xs.length - 1) / 2)];
}
