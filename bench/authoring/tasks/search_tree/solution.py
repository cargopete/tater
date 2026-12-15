def insert(tree: Tree, value: int) -> Tree:
    match tree:
        case Leaf():
            return Node(Leaf(), value, Leaf())
        case Node(left, here, right):
            if value < here:
                return Node(insert(left, value), here, right)
            if value > here:
                return Node(left, here, insert(right, value))
            return tree


def contains(tree: Tree, value: int) -> bool:
    while isinstance(tree, Node):
        if value == tree.value:
            return True
        tree = tree.left if value < tree.value else tree.right
    return False


def in_order(tree: Tree) -> list[int]:
    match tree:
        case Leaf():
            return []
        case Node(left, here, right):
            return [*in_order(left), here, *in_order(right)]


def height(tree: Tree) -> int:
    match tree:
        case Leaf():
            return 0
        case Node(left, _, right):
            return 1 + max(height(left), height(right))
