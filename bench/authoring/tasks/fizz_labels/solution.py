def label(n: int) -> str:
    if n % 15 == 0:
        return "fizzbuzz"
    if n % 3 == 0:
        return "fizz"
    if n % 5 == 0:
        return "buzz"
    return str(n)


def labels(count: int) -> list[str]:
    return [label(n) for n in range(1, count + 1)]
