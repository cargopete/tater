export function steps(n: number): number {
  let count = 0;
  for (let x = n; x !== 1; count++) x = x % 2 === 0 ? x / 2 : 3 * x + 1;
  return count;
}

export function longestStart(limit: number): number {
  let best = 1;
  for (let n = 2; n <= limit; n++) if (steps(n) > steps(best)) best = n;
  return best;
}
