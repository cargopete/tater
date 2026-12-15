export function rowSums(m: number[][]): number[] {
  return m.map((row) => row.reduce((sum, x) => sum + x, 0));
}

export function isSquare(m: number[][]): boolean {
  return m.every((row) => row.length === m.length);
}

export function transpose(m: number[][]): number[][] {
  return m.length === 0 ? [] : m[0].map((_, column) => m.map((row) => row[column]));
}
