export function area(shape: Shape): number {
  switch (shape.kind) {
    case "Circle":
      return Math.floor((shape.radius * shape.radius * 355) / 113);
    case "Rect":
      return shape.width * shape.height;
    case "Square":
      return shape.side * shape.side;
  }
}

export function totalArea(shapes: Shape[]): number {
  return shapes.reduce((sum, shape) => sum + area(shape), 0);
}

export function scale(shape: Shape, by: number): Shape {
  switch (shape.kind) {
    case "Circle":
      return { kind: "Circle", radius: shape.radius * by };
    case "Rect":
      return { kind: "Rect", width: shape.width * by, height: shape.height * by };
    case "Square":
      return { kind: "Square", side: shape.side * by };
  }
}
