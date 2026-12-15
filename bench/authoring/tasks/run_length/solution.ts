export function encode(xs: number[]): Run[] {
  const runs: Run[] = [];
  for (const value of xs) {
    const last = runs.at(-1);
    if (last && last.value === value) last.count++;
    else runs.push({ value, count: 1 });
  }
  return runs;
}

export function decode(runs: Run[]): number[] {
  return runs.flatMap(({ value, count }) => Array<number>(count).fill(value));
}
