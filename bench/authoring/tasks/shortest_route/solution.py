def explore(towns: int, roads: list[Road], start: int) -> list[tuple[int, list[int]] | None]:
    best: list[tuple[int, list[int]] | None] = [None] * towns
    best[start] = (0, [start])
    for _ in range(towns):
        for road in roads:
            here, there = best[road.from_town], best[road.to_town]
            if here and (there is None or here[0] + road.length < there[0]):
                best[road.to_town] = (here[0] + road.length, [*here[1], road.to_town])
    return best


def distances(towns: int, roads: list[Road], start: int) -> list[int | None]:
    return [found[0] if found else None for found in explore(towns, roads, start)]


def shortest_route(towns: int, roads: list[Road], start: int, goal: int) -> list[int] | None:
    found = explore(towns, roads, start)[goal]
    return found[1] if found else None
