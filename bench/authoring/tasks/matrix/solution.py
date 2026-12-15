def row_sums(m: list[list[int]]) -> list[int]:
    return [sum(row) for row in m]


def is_square(m: list[list[int]]) -> bool:
    return all(len(row) == len(m) for row in m)


def transpose(m: list[list[int]]) -> list[list[int]]:
    return [list(column) for column in zip(*m)]
