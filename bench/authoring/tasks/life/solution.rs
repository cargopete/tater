fn live_neighbours(grid: &[Vec<bool>], y: usize, x: usize) -> usize {
    let rows = y.saturating_sub(1)..(y + 2).min(grid.len());
    let columns = x.saturating_sub(1)..(x + 2).min(grid[y].len());
    let live = rows.flat_map(|r| columns.clone().map(move |c| (r, c))).filter(|&(r, c)| grid[r][c]).count();
    live - usize::from(grid[y][x])
}

pub fn next_generation(grid: Vec<Vec<bool>>) -> Vec<Vec<bool>> {
    let next = |y: usize, x: usize| matches!((grid[y][x], live_neighbours(&grid, y, x)), (_, 3) | (true, 2));
    (0..grid.len()).map(|y| (0..grid[y].len()).map(|x| next(y, x)).collect()).collect()
}

pub fn after(grid: Vec<Vec<bool>>, generations: i64) -> Vec<Vec<bool>> {
    (0..generations).fold(grid, |grid, _| next_generation(grid))
}

pub fn population(grid: Vec<Vec<bool>>) -> i64 {
    grid.iter().flatten().filter(|live| **live).count() as i64
}
