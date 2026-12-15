pub fn majority(servers: i64) -> i64 {
    servers / 2 + 1
}

pub fn commit_index(match_index: Vec<i64>, current: i64) -> i64 {
    let mut highest_first = match_index;
    highest_first.sort_by(|a, b| b.cmp(a));
    let quorum = majority(highest_first.len() as i64) as usize;
    highest_first[quorum - 1].max(current)
}
