def insertion_point(xs: list[int], target: int) -> int:
    low, high = 0, len(xs)
    while low < high:
        middle = (low + high) // 2
        if xs[middle] < target:
            low = middle + 1
        else:
            high = middle
    return low


def find(xs: list[int], target: int) -> int | None:
    at = insertion_point(xs, target)
    return at if at < len(xs) and xs[at] == target else None
