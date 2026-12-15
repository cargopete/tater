export function insertionPoint(xs: number[], target: number): number {
  let low = 0;
  let high = xs.length;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    if (xs[middle] < target) low = middle + 1;
    else high = middle;
  }
  return low;
}

export function find(xs: number[], target: number): number | null {
  const at = insertionPoint(xs, target);
  return xs[at] === target ? at : null;
}
