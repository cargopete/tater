pub fn turn_left(heading: Heading) -> Heading {
    match heading {
        Heading::North => Heading::West,
        Heading::West => Heading::South,
        Heading::South => Heading::East,
        Heading::East => Heading::North,
    }
}

pub fn turn_right(heading: Heading) -> Heading {
    turn_left(turn_left(turn_left(heading)))
}

pub fn drive(robot: Robot, moves: Vec<Move>, width: i64, height: i64) -> Robot {
    let Robot { mut x, mut y, mut heading } = robot;
    for step in moves {
        match step {
            Move::Left => heading = turn_left(heading),
            Move::Right => heading = turn_right(heading),
            Move::Forward => {
                let (dx, dy) = match heading {
                    Heading::North => (0, 1),
                    Heading::East => (1, 0),
                    Heading::South => (0, -1),
                    Heading::West => (-1, 0),
                };
                if (0..width).contains(&(x + dx)) && (0..height).contains(&(y + dy)) {
                    x += dx;
                    y += dy;
                }
            }
        }
    }
    Robot { x, y, heading }
}
