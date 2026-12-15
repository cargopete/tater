def turn_right(heading: Heading) -> Heading:
    match heading:
        case North():
            return East()
        case East():
            return South()
        case South():
            return West()
        case West():
            return North()


def turn_left(heading: Heading) -> Heading:
    return turn_right(turn_right(turn_right(heading)))


def drive(robot: Robot, moves: list[Move], width: int, height: int) -> Robot:
    x, y, heading = robot.x, robot.y, robot.heading
    for move in moves:
        match move:
            case Left():
                heading = turn_left(heading)
            case Right():
                heading = turn_right(heading)
            case Forward():
                dx = isinstance(heading, East) - isinstance(heading, West)
                dy = isinstance(heading, North) - isinstance(heading, South)
                if 0 <= x + dx < width and 0 <= y + dy < height:
                    x, y = x + dx, y + dy
    return Robot(x, y, heading)
