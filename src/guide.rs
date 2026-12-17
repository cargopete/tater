//! The offline language guide, checked against this compiler in tests.

pub const TOPICS: &[(&str, &str)] = &[
    ("syntax", include_str!("../docs/guide/syntax.md")),
    ("effects", include_str!("../docs/guide/effects.md")),
    ("contracts", include_str!("../docs/guide/contracts.md")),
    ("machines", include_str!("../docs/guide/machines.md")),
    ("rules", include_str!("../docs/guide/rules.md")),
    ("tools", include_str!("../docs/guide/tools.md")),
    ("pitfalls", include_str!("../docs/guide/pitfalls.md")),
    ("commands", include_str!("../docs/guide/commands.md")),
];

pub fn topics() -> String {
    TOPICS.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ")
}

pub fn render(topic: Option<&str>) -> Option<String> {
    match topic {
        Some(name) => TOPICS.iter().find(|(topic, _)| *topic == name).map(|(_, text)| text.to_string()),
        None => Some(format!("# tato guide\n\nTopics: {}\n\n{}", topics(), TOPICS.iter().map(|(_, text)| *text).collect::<Vec<_>>().join("\n"))),
    }
}
