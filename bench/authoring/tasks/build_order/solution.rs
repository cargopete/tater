pub fn build_order(count: i64, edges: Vec<Edge>) -> Result<Vec<i64>, OrderError> {
    let mut waiting: Vec<i64> = (0..count).collect();
    let mut order = vec![];
    while !waiting.is_empty() {
        let ready = waiting.iter().position(|p| !edges.iter().any(|e| e.after == *p && waiting.contains(&e.before)));
        match ready {
            Some(i) => order.push(waiting.remove(i)),
            None => return Err(OrderError::Cycle(waiting)),
        }
    }
    Ok(order)
}
