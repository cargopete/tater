export function discounted(cents: number, percent: number): number {
  const clamped = Math.max(0, Math.min(100, percent));
  return cents - Math.floor((cents * clamped) / 100);
}
