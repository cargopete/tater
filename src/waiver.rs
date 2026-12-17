//! Date-explicit rule waivers. Library callers never consult the wall clock.
use crate::{
    ast::Item,
    diag::{Diag, Edit, Fix},
};

fn leap(y: u32) -> bool {
    y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400))
}

pub fn valid_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) {
        return false;
    }
    let y: u32 = s[..4].parse().unwrap();
    let m: usize = s[5..7].parse().unwrap();
    let d: u32 = s[8..].parse().unwrap();
    let days = [31, if leap(y) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    y > 0 && (1..=12).contains(&m) && d > 0 && d <= days[m - 1]
}

/// UTC calendar date for a Unix timestamp, used at the CLI boundary.
pub fn date_from_unix(seconds: u64) -> String {
    let mut days = seconds / 86400;
    let mut year = 1970;
    while days >= if leap(year) { 366 } else { 365 } {
        days -= if leap(year) { 366 } else { 365 };
        year += 1;
    }
    let months = [31, if leap(year) { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut month = 0;
    while days >= months[month] {
        days -= months[month];
        month += 1;
    }
    format!("{year:04}-{:02}-{:02}", month + 1, days + 1)
}

pub(crate) fn apply(items: &[Item], diags: &mut Vec<Diag>, today: Option<&str>) {
    for item in items {
        let Item::Fn(f) = item else { continue };
        for w in &f.waivers {
            if !valid_date(&w.until) || w.rule.trim().is_empty() || w.reason.trim().is_empty() {
                diags.push(Diag::error(
                    "E0603",
                    w.span,
                    "waiver requires a rule, a nonempty reason and a valid YYYY-MM-DD date",
                    vec![Fix::suggested("remove the waiver", vec![Edit::delete(w.span)])],
                ));
                continue;
            }
            let code_message = match today {
                None => Some(("E0603", "checking waivers requires an explicit date")),
                Some(t) if w.until.as_str() < t => Some(("E0604", "waiver has expired")),
                Some(_) => {
                    let rules: Vec<_> = items
                        .iter()
                        .filter_map(|item| match item {
                            Item::Rule(r) if r.name == w.rule => Some(r.span),
                            _ => None,
                        })
                        .collect();
                    if let Some(i) =
                        diags.iter().position(|d| d.code == "E0601" && d.span == f.name_span && d.notes.iter().any(|(_, span)| rules.contains(span)))
                    {
                        diags.remove(i);
                        None
                    } else {
                        Some(("E0605", "waiver excuses no rule violation"))
                    }
                }
            };
            if let Some((code, message)) = code_message {
                diags.push(Diag::error(code, w.span, message, vec![Fix::suggested("remove the waiver", vec![Edit::delete(w.span)])]));
            }
        }
    }
    crate::diag::sort_diags(diags);
}
