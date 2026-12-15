fn execute(op: &Op, stack: &mut Vec<i64>) -> Option<()> {
    match op {
        Op::Push(value) => stack.push(*value),
        Op::Dup => stack.push(*stack.last()?),
        Op::Drop => drop(stack.pop()?),
        Op::Plus | Op::Times | Op::Swap => {
            let (top, below) = (stack.pop()?, stack.pop()?);
            match op {
                Op::Plus => stack.push(below + top),
                Op::Times => stack.push(below * top),
                _ => stack.extend([top, below]),
            }
        }
    }
    Some(())
}

pub fn run(ops: Vec<Op>) -> Result<Vec<i64>, VmError> {
    let mut stack = vec![];
    for (at, op) in ops.iter().enumerate() {
        execute(op, &mut stack).ok_or(VmError::Underflow(at as i64))?;
    }
    Ok(stack)
}
