export function delays(baseMs: number, factor: number, capMs: number, attempts: number): number[] {
  const out: number[] = [];
  let wait = Math.min(baseMs, capMs);
  for (let i = 0; i < attempts; i++) {
    out.push(wait);
    wait = Math.min(wait * factor, capMs);
  }
  return out;
}

export function totalWait(waits: number[]): number {
  return waits.reduce((sum, wait) => sum + wait, 0);
}
