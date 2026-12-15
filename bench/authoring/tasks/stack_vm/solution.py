def run(ops: list[Op]) -> Result[list[int], VmError]:
    stack: list[int] = []
    for at, op in enumerate(ops):
        needs = {Push: 0, Plus: 2, Times: 2, Dup: 1, Drop: 1, Swap: 2}[type(op)]
        if len(stack) < needs:
            return Err(Underflow(at))
        match op:
            case Push(value):
                stack.append(value)
            case Plus():
                stack.append(stack.pop() + stack.pop())
            case Times():
                stack.append(stack.pop() * stack.pop())
            case Dup():
                stack.append(stack[-1])
            case Drop():
                stack.pop()
            case Swap():
                stack[-1], stack[-2] = stack[-2], stack[-1]
    return Ok(stack)
