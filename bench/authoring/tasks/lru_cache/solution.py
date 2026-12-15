def get(cache: list[Entry], key: int) -> int | None:
    return next((entry.value for entry in cache if entry.key == key), None)


def touch(cache: list[Entry], key: int) -> list[Entry]:
    return [*(e for e in cache if e.key != key), *(e for e in cache if e.key == key)]


def put(cache: list[Entry], capacity: int, key: int, value: int) -> list[Entry]:
    return [*(e for e in cache if e.key != key), Entry(key, value)][-capacity:]
