pub fn area(shape: Shape) -> i64 {
    match shape {
        Shape::Circle(radius) => radius * radius * 355 / 113,
        Shape::Rect(width, height) => width * height,
        Shape::Square(side) => side * side,
    }
}

pub fn total_area(shapes: Vec<Shape>) -> i64 {
    shapes.into_iter().map(area).sum()
}

pub fn scale(shape: Shape, by: i64) -> Shape {
    match shape {
        Shape::Circle(radius) => Shape::Circle(radius * by),
        Shape::Rect(width, height) => Shape::Rect(width * by, height * by),
        Shape::Square(side) => Shape::Square(side * by),
    }
}
