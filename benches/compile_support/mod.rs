use std::fmt::Write;

pub fn corpus() -> String {
    let mut source = String::new();
    for i in 0..20_000 {
        writeln!(source, "fn unit_{i}(x: Int) -> Int {{\n  let y = x + {i};\n  let z = y * 2;\n  z - x\n}}").unwrap();
    }
    source
}

pub fn regression(current: f64, baseline: f64) -> bool {
    !current.is_finite() || !baseline.is_finite() || current <= 0.0 || baseline <= 0.0 || current < baseline * 0.9
}
