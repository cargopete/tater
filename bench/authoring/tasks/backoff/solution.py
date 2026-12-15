def delays(base_ms: int, factor: int, cap_ms: int, attempts: int) -> list[int]:
    out: list[int] = []
    wait = min(base_ms, cap_ms)
    for _ in range(attempts):
        out.append(wait)
        wait = min(wait * factor, cap_ms)
    return out


def total_wait(waits: list[int]) -> int:
    return sum(waits)
