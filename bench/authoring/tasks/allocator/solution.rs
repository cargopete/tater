/// Start and size of every stretch between blocks, empty ones included.
fn gaps(blocks: &[Block], capacity: i64) -> Vec<(i64, i64)> {
    let starts = std::iter::once(0).chain(blocks.iter().map(|b| b.start + b.size));
    let ends = blocks.iter().map(|b| b.start).chain([capacity]);
    starts.zip(ends).map(|(start, end)| (start, end - start)).collect()
}

pub fn largest_gap(blocks: Vec<Block>, capacity: i64) -> i64 {
    gaps(&blocks, capacity).into_iter().map(|(_, size)| size).max().unwrap_or(0)
}

pub fn serve(mut blocks: Vec<Block>, capacity: i64, request: Request) -> Result<Vec<Block>, AllocError> {
    let taken = |owner: i64| blocks.iter().position(|b| b.owner == owner);
    match request {
        Request::Free(owner) => {
            let i = taken(owner).ok_or(AllocError::NotAllocated(owner))?;
            blocks.remove(i);
            Ok(blocks)
        }
        Request::Alloc(owner, _) if taken(owner).is_some() => Err(AllocError::AlreadyAllocated(owner)),
        Request::Alloc(owner, size) => match gaps(&blocks, capacity).into_iter().position(|(_, room)| room >= size) {
            // Gap i lies right before block i.
            Some(i) => {
                let (start, _) = gaps(&blocks, capacity)[i];
                blocks.insert(i, Block { owner, start, size });
                Ok(blocks)
            }
            None => Err(AllocError::OutOfMemory(largest_gap(blocks, capacity))),
        },
    }
}

pub fn serve_all(capacity: i64, requests: Vec<Request>) -> Result<Vec<Block>, AllocError> {
    requests.into_iter().try_fold(vec![], |blocks, request| serve(blocks, capacity, request))
}
