/** Every position a match can end at when it starts at one of `starts`. */
function ends(pattern: Pattern, input: number[], starts: Set<number>): Set<number> {
  const step = (fits: (symbol: number) => boolean) =>
    new Set([...starts].filter((i) => i < input.length && fits(input[i]!)).map((i) => i + 1));
  switch (pattern.kind) {
    case "Empty":
      return starts;
    case "Exactly":
      return step((symbol) => symbol === pattern.symbol);
    case "AnySymbol":
      return step(() => true);
    case "Then":
      return ends(pattern.second, input, ends(pattern.first, input, starts));
    case "Either":
      return new Set([...ends(pattern.left, input, starts), ...ends(pattern.right, input, starts)]);
    case "Repeat": {
      let reached = starts;
      for (;;) {
        const more = new Set([...reached, ...ends(pattern.inner, input, reached)]);
        if (more.size === reached.size) return reached;
        reached = more;
      }
    }
  }
}

export function matches(pattern: Pattern, input: number[]): boolean {
  return ends(pattern, input, new Set([0])).has(input.length);
}

export function longestPrefix(pattern: Pattern, input: number[]): number | null {
  const found = ends(pattern, input, new Set([0]));
  return found.size === 0 ? null : Math.max(...found);
}
