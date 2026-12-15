def append(follower: Follower, request: Request) -> Outcome:
    if request.term < follower.term:
        return Outcome(follower, StaleTerm(follower.term))
    log, previous = follower.log, request.prev_index
    current = Follower(request.term, log, follower.commit)
    if len(log) < previous:
        return Outcome(current, Mismatch(len(log) + 1))
    if previous > 0 and log[previous - 1].term != request.prev_term:
        conflict = log[previous - 1].term
        return Outcome(current, Mismatch(1 + next(i for i, entry in enumerate(log) if entry.term == conflict)))
    for i, entry in enumerate(request.entries):
        if previous + i >= len(log) or log[previous + i].term != entry.term:
            log = log[: previous + i] + request.entries[i:]
            break
    last = previous + len(request.entries)
    commit = max(follower.commit, min(request.leader_commit, last))
    return Outcome(Follower(request.term, log, commit), Accepted(last))
