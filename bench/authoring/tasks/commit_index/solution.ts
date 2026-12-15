export function majority(servers: number): number {
  return Math.floor(servers / 2) + 1;
}

export function commitIndex(matchIndex: number[], current: number): number {
  const highestFirst = [...matchIndex].sort((a, b) => b - a);
  return Math.max(current, highestFirst[majority(matchIndex.length) - 1]);
}
