def encode(xs: list[int]) -> list[Run]:
    runs: list[Run] = []
    for x in xs:
        if runs and runs[-1].value == x:
            runs[-1] = Run(x, runs[-1].count + 1)
        else:
            runs.append(Run(x, 1))
    return runs


def decode(runs: list[Run]) -> list[int]:
    return [run.value for run in runs for _ in range(run.count)]
