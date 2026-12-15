pub fn insert(tree: Tree, value: i64) -> Tree {
    match tree {
        Tree::Leaf => Tree::Node(Box::new(Tree::Leaf), value, Box::new(Tree::Leaf)),
        Tree::Node(left, here, right) if value < here => Tree::Node(Box::new(insert(*left, value)), here, right),
        Tree::Node(left, here, right) if value > here => Tree::Node(left, here, Box::new(insert(*right, value))),
        same => same,
    }
}

pub fn contains(tree: Tree, value: i64) -> bool {
    match tree {
        Tree::Leaf => false,
        Tree::Node(left, here, right) => value == here || contains(if value < here { *left } else { *right }, value),
    }
}

pub fn in_order(tree: Tree) -> Vec<i64> {
    match tree {
        Tree::Leaf => vec![],
        Tree::Node(left, here, right) => {
            let mut out = in_order(*left);
            out.push(here);
            out.extend(in_order(*right));
            out
        }
    }
}

pub fn height(tree: Tree) -> i64 {
    match tree {
        Tree::Leaf => 0,
        Tree::Node(left, _, right) => 1 + height(*left).max(height(*right)),
    }
}
