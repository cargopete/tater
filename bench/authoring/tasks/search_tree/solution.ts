export function insert(tree: Tree, value: number): Tree {
  if (tree.kind === "Leaf") return { kind: "Node", left: tree, value, right: tree };
  if (value < tree.value) return { ...tree, left: insert(tree.left, value) };
  if (value > tree.value) return { ...tree, right: insert(tree.right, value) };
  return tree;
}

export function contains(tree: Tree, value: number): boolean {
  if (tree.kind === "Leaf") return false;
  return value === tree.value || contains(value < tree.value ? tree.left : tree.right, value);
}

export function inOrder(tree: Tree): number[] {
  return tree.kind === "Leaf" ? [] : [...inOrder(tree.left), tree.value, ...inOrder(tree.right)];
}

export function height(tree: Tree): number {
  return tree.kind === "Leaf" ? 0 : 1 + Math.max(height(tree.left), height(tree.right));
}
