/// `level` is the indentation of this value, or None when printing on one line.
fn show(json: &Json, level: Option<usize>) -> String {
    let inner = level.map(|l| l + 1);
    let newline = |level: Option<usize>| level.map_or(String::new(), |l| format!("\n{}", "  ".repeat(l)));
    let wrap = |open: &str, parts: Vec<String>, close: &str| {
        if parts.is_empty() {
            return format!("{open}{close}");
        }
        let separator = format!(",{}", newline(inner));
        format!("{open}{}{}{}{close}", newline(inner), parts.join(&separator), newline(level))
    };
    match json {
        Json::Null => "null".to_string(),
        Json::Flag(value) => value.to_string(),
        Json::Number(value) => value.to_string(),
        Json::Str(value) => format!("\"{value}\""),
        Json::Arr(items) => wrap("[", items.iter().map(|item| show(item, inner)).collect(), "]"),
        Json::Obj(fields) => {
            let colon = if level.is_some() { ": " } else { ":" };
            wrap("{", fields.iter().map(|f| format!("\"{}\"{colon}{}", f.key, show(&f.value, inner))).collect(), "}")
        }
    }
}

pub fn compact(json: Json) -> String {
    show(&json, None)
}

pub fn pretty(json: Json) -> String {
    show(&json, Some(0))
}
