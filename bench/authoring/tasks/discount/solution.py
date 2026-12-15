def discounted(cents: int, percent: int) -> int:
    percent = max(0, min(100, percent))
    return cents - cents * percent // 100
