def gaps(blocks: list[Block], capacity: int) -> list[tuple[int, int]]:
    """Start and size of every stretch between blocks, empty ones included."""
    starts = [0, *(b.start + b.size for b in blocks)]
    ends = [*(b.start for b in blocks), capacity]
    return [(start, end - start) for start, end in zip(starts, ends)]


def largest_gap(blocks: list[Block], capacity: int) -> int:
    return max(size for _, size in gaps(blocks, capacity))


def serve(blocks: list[Block], capacity: int, request: Request) -> Result[list[Block], AllocError]:
    taken = any(b.owner == request.owner for b in blocks)
    match request:
        case Free(owner):
            return Ok([b for b in blocks if b.owner != owner]) if taken else Err(NotAllocated(owner))
        case Alloc(owner, size):
            if taken:
                return Err(AlreadyAllocated(owner))
            for start, room in gaps(blocks, capacity):
                if room >= size:
                    return Ok(sorted([*blocks, Block(owner, start, size)], key=lambda b: b.start))
            return Err(OutOfMemory(largest_gap(blocks, capacity)))


def serve_all(capacity: int, requests: list[Request]) -> Result[list[Block], AllocError]:
    blocks: list[Block] = []
    for request in requests:
        match serve(blocks, capacity, request):
            case Ok(after):
                blocks = after
            case Err() as error:
                return error
    return Ok(blocks)
