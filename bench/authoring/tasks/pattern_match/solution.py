def ends(pattern: Pattern, input: list[int], starts: set[int]) -> set[int]:
    """Every position a match can end at when it starts at one of `starts`."""
    match pattern:
        case Empty():
            return starts
        case Exactly(symbol):
            return {i + 1 for i in starts if i < len(input) and input[i] == symbol}
        case AnySymbol():
            return {i + 1 for i in starts if i < len(input)}
        case Then(first, second):
            return ends(second, input, ends(first, input, starts))
        case Either(left, right):
            return ends(left, input, starts) | ends(right, input, starts)
        case Repeat(inner):
            reached = starts
            while not (more := ends(inner, input, reached)) <= reached:
                reached = reached | more
            return reached


def matches(pattern: Pattern, input: list[int]) -> bool:
    return len(input) in ends(pattern, input, {0})


def longest_prefix(pattern: Pattern, input: list[int]) -> int | None:
    return max(ends(pattern, input, {0}), default=None)
