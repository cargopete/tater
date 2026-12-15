def first_index(xs: list[int], target: int) -> int | None:
    return next((i for i, x in enumerate(xs) if x == target), None)


def last_index(xs: list[int], target: int) -> int | None:
    return next((i for i in range(len(xs) - 1, -1, -1) if xs[i] == target), None)


def count_of(xs: list[int], target: int) -> int:
    return xs.count(target)
