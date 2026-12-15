pub fn encode(xs: Vec<i64>) -> Vec<Run> {
    xs.chunk_by(|a, b| a == b).map(|run| Run { value: run[0], count: run.len() as i64 }).collect()
}

pub fn decode(runs: Vec<Run>) -> Vec<i64> {
    runs.into_iter().flat_map(|run| std::iter::repeat_n(run.value, run.count as usize)).collect()
}
