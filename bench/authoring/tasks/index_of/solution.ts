function found(index: number): number | null {
  return index === -1 ? null : index;
}

export function firstIndex(xs: number[], target: number): number | null {
  return found(xs.indexOf(target));
}

export function lastIndex(xs: number[], target: number): number | null {
  return found(xs.lastIndexOf(target));
}

export function countOf(xs: number[], target: number): number {
  return xs.filter((x) => x === target).length;
}
