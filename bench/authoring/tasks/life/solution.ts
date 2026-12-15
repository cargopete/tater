function liveNeighbours(grid: boolean[][], y: number, x: number): number {
  let count = 0;
  for (const dy of [-1, 0, 1]) {
    for (const dx of [-1, 0, 1]) {
      if ((dy !== 0 || dx !== 0) && grid[y + dy]?.[x + dx]) count += 1;
    }
  }
  return count;
}

export function nextGeneration(grid: boolean[][]): boolean[][] {
  return grid.map((row, y) =>
    row.map((live, x) => {
      const around = liveNeighbours(grid, y, x);
      return around === 3 || (live && around === 2);
    }),
  );
}

export function after(grid: boolean[][], generations: number): boolean[][] {
  for (let i = 0; i < generations; i += 1) grid = nextGeneration(grid);
  return grid;
}

export function population(grid: boolean[][]): number {
  return grid.flat().filter(Boolean).length;
}
