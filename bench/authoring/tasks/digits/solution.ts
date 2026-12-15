export function digitSum(n: number): number {
  return [...String(n)].reduce((sum, digit) => sum + Number(digit), 0);
}

export function reversedDigits(n: number): number {
  return Number([...String(n)].reverse().join(""));
}

export function isPalindrome(n: number): boolean {
  return reversedDigits(n) === n;
}
