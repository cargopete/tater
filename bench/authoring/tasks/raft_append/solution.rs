pub fn append(mut follower: Follower, request: Request) -> Outcome {
    if request.term < follower.term {
        let reply = Reply::StaleTerm(follower.term);
        return Outcome { follower, reply };
    }
    follower.term = request.term;
    let previous = request.prev_index as usize;
    if follower.log.len() < previous {
        let reply = Reply::Mismatch(follower.log.len() as i64 + 1);
        return Outcome { follower, reply };
    }
    if previous > 0 && follower.log[previous - 1].term != request.prev_term {
        let term = follower.log[previous - 1].term;
        let first = follower.log.iter().take_while(|entry| entry.term != term).count();
        return Outcome { follower, reply: Reply::Mismatch(first as i64 + 1) };
    }
    let last = request.prev_index + request.entries.len() as i64;
    for (i, entry) in request.entries.into_iter().enumerate() {
        if follower.log.get(previous + i).is_none_or(|old| old.term != entry.term) {
            follower.log.truncate(previous + i);
            follower.log.push(entry);
        }
    }
    follower.commit = follower.commit.max(request.leader_commit.min(last));
    Outcome { follower, reply: Reply::Accepted(last) }
}
