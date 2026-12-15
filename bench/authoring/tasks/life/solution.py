def live_neighbours(grid: list[list[bool]], y: int, x: int) -> int:
    rows = grid[max(0, y - 1) : y + 2]
    return sum(sum(row[max(0, x - 1) : x + 2]) for row in rows) - grid[y][x]


def next_generation(grid: list[list[bool]]) -> list[list[bool]]:
    return [
        [live_neighbours(grid, y, x) == 3 or (live and live_neighbours(grid, y, x) == 2) for x, live in enumerate(row)]
        for y, row in enumerate(grid)
    ]


def after(grid: list[list[bool]], generations: int) -> list[list[bool]]:
    for _ in range(generations):
        grid = next_generation(grid)
    return grid


def population(grid: list[list[bool]]) -> int:
    return sum(map(sum, grid))
