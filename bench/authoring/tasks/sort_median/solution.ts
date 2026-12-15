export function sortedInts(xs: number[]): number[] {
  return [...xs].sort((a, b) => a - b);
}

export function median(xs: number[]): number | null {
  return xs.length === 0 ? null : sortedInts(xs)[Math.floor((xs.length - 1) / 2)];
}
