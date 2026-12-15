export function label(n: number): string {
  if (n % 15 === 0) return "fizzbuzz";
  if (n % 3 === 0) return "fizz";
  if (n % 5 === 0) return "buzz";
  return String(n);
}

export function labels(count: number): string[] {
  return Array.from({ length: count }, (_, i) => label(i + 1));
}
