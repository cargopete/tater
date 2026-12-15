def next_light(light: Light) -> Light:
    match light:
        case Red():
            return Green()
        case Green():
            return Amber()
        case Amber():
            return Red()


def seconds(light: Light) -> int:
    match light:
        case Red():
            return 30
        case Green():
            return 25
        case Amber():
            return 5


def light_after(light: Light, steps: int) -> Light:
    for _ in range(steps):
        light = next_light(light)
    return light


def total_seconds(lights: list[Light]) -> int:
    return sum(seconds(light) for light in lights)
