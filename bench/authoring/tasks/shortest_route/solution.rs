type Best = Option<(i64, Vec<i64>)>;

fn explore(towns: i64, roads: &[Road], start: i64) -> Vec<Best> {
    let mut best: Vec<Best> = vec![None; towns as usize];
    best[start as usize] = Some((0, vec![start]));
    for _ in 0..towns {
        for road in roads {
            let Some((distance, route)) = best[road.from_town as usize].clone() else { continue };
            let distance = distance + road.length;
            let there = &mut best[road.to_town as usize];
            if there.as_ref().is_none_or(|(old, _)| distance < *old) {
                *there = Some((distance, [route, vec![road.to_town]].concat()));
            }
        }
    }
    best
}

pub fn distances(towns: i64, roads: Vec<Road>, start: i64) -> Vec<Option<i64>> {
    explore(towns, &roads, start).into_iter().map(|best| best.map(|(distance, _)| distance)).collect()
}

pub fn shortest_route(towns: i64, roads: Vec<Road>, start: i64, goal: i64) -> Option<Vec<i64>> {
    explore(towns, &roads, start).swap_remove(goal as usize).map(|(_, route)| route)
}
