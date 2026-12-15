const CLOCKWISE = ["North", "East", "South", "West"] as const;

function turned(heading: Heading, quarters: number): Heading {
  return { kind: CLOCKWISE[(CLOCKWISE.indexOf(heading.kind) + quarters) % 4] };
}

export function turnLeft(heading: Heading): Heading {
  return turned(heading, 3);
}

export function turnRight(heading: Heading): Heading {
  return turned(heading, 1);
}

export function drive(robot: Robot, moves: Move[], width: number, height: number): Robot {
  let { x, y, heading } = robot;
  for (const move of moves) {
    if (move.kind === "Left") heading = turnLeft(heading);
    else if (move.kind === "Right") heading = turnRight(heading);
    else {
      const nextX = x + (heading.kind === "East" ? 1 : heading.kind === "West" ? -1 : 0);
      const nextY = y + (heading.kind === "North" ? 1 : heading.kind === "South" ? -1 : 0);
      if (nextX >= 0 && nextX < width && nextY >= 0 && nextY < height) [x, y] = [nextX, nextY];
    }
  }
  return { x, y, heading };
}
