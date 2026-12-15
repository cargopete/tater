pub fn row_sums(m: Vec<Vec<i64>>) -> Vec<i64> {
    m.iter().map(|row| row.iter().sum()).collect()
}

pub fn is_square(m: Vec<Vec<i64>>) -> bool {
    m.iter().all(|row| row.len() == m.len())
}

pub fn transpose(m: Vec<Vec<i64>>) -> Vec<Vec<i64>> {
    let columns = m.first().map_or(0, Vec::len);
    (0..columns).map(|column| m.iter().map(|row| row[column]).collect()).collect()
}
