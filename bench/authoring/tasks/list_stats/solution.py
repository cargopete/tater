def total(xs: list[int]) -> int:
    return sum(xs)


def largest(xs: list[int]) -> int | None:
    return max(xs, default=None)


def average(xs: list[int]) -> int | None:
    if not xs:
        return None
    size = abs(sum(xs)) // len(xs)
    return size if sum(xs) >= 0 else -size
