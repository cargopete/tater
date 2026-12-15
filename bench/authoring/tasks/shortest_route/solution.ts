type Best = { distance: number; route: number[] };

function explore(roads: Road[], start: number): Map<number, Best> {
  const best = new Map<number, Best>([[start, { distance: 0, route: [start] }]]);
  for (let changed = true; changed; ) {
    changed = false;
    for (const road of roads) {
      const from = best.get(road.fromTown);
      if (!from) continue;
      const distance = from.distance + road.length;
      if (distance < (best.get(road.toTown)?.distance ?? Infinity)) {
        best.set(road.toTown, { distance, route: [...from.route, road.toTown] });
        changed = true;
      }
    }
  }
  return best;
}

export function distances(towns: number, roads: Road[], start: number): Array<number | null> {
  const best = explore(roads, start);
  return Array.from({ length: towns }, (_, town) => best.get(town)?.distance ?? null);
}

export function shortestRoute(towns: number, roads: Road[], start: number, goal: number): number[] | null {
  return explore(roads, start).get(goal)?.route ?? null;
}
