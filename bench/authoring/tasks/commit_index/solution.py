def majority(servers: int) -> int:
    return servers // 2 + 1


def commit_index(match_index: list[int], current: int) -> int:
    highest_first = sorted(match_index, reverse=True)
    return max(current, highest_first[majority(len(match_index)) - 1])
