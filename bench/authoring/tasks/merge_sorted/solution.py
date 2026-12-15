def merge(xs: list[int], ys: list[int]) -> list[int]:
    out: list[int] = []
    i = j = 0
    while i < len(xs) and j < len(ys):
        if xs[i] <= ys[j]:
            out.append(xs[i])
            i += 1
        else:
            out.append(ys[j])
            j += 1
    return out + xs[i:] + ys[j:]


def is_ascending(xs: list[int]) -> bool:
    return all(a <= b for a, b in zip(xs, xs[1:]))
