def area(shape: Shape) -> int:
    match shape:
        case Circle(radius):
            return radius * radius * 355 // 113
        case Rect(width, height):
            return width * height
        case Square(side):
            return side * side


def total_area(shapes: list[Shape]) -> int:
    return sum(area(shape) for shape in shapes)


def scale(shape: Shape, by: int) -> Shape:
    match shape:
        case Circle(radius):
            return Circle(radius * by)
        case Rect(width, height):
            return Rect(width * by, height * by)
        case Square(side):
            return Square(side * by)
