//! `tato yap`: a plain-language rant in, named concepts and a checked `.tato` program out.
//!
//! The model's reply is plain text, so a recorded reply and a live one are the same thing:
//!
//! ```text
//! concept: Name | one-line gloss
//! --- file main.tato
//! <tato source up to the next `--- file` line>
//! ```
//!
//! Nothing is trusted: every file in a reply must pass `tato check` and `tato test` (with at least one test) before it is accepted.

use crate::diag::render_human;

/// One named concept and its one-line gloss.
#[derive(Debug, PartialEq)]
pub struct Concept {
    pub name: String,
    pub gloss: String,
}

#[derive(Debug, PartialEq)]
pub struct Reply {
    pub concepts: Vec<Concept>,
    /// `(file name, source)`.
    pub files: Vec<(String, String)>,
}

const FILE_MARK: &str = "--- file ";

/// Split a model reply into concepts and files. Text before the first `--- file` that is not a `concept:` line is ignored.
pub fn parse_reply(text: &str) -> Result<Reply, String> {
    let mut concepts = Vec::new();
    let mut files: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix(FILE_MARK) {
            files.push((name.trim().to_string(), String::new()));
        } else if let Some((_, src)) = files.last_mut() {
            src.push_str(line);
            src.push('\n');
        } else if let Some(rest) = line.strip_prefix("concept:") {
            let (name, gloss) = rest.split_once('|').ok_or_else(|| format!("concept line needs `Name | gloss`: {}", line))?;
            let (name, gloss) = (name.trim(), gloss.trim());
            if name.is_empty() || gloss.is_empty() {
                return Err(format!("concept line needs a name and a gloss: {}", line));
            }
            concepts.push(Concept { name: name.into(), gloss: gloss.into() });
        }
    }
    if concepts.is_empty() {
        return Err("the reply names no concepts (`concept: Name | gloss`)".into());
    }
    if files.is_empty() {
        return Err("the reply has no `--- file <name>.tato` section".into());
    }
    for (name, src) in &mut files {
        let ok = name.ends_with(".tato") && !name.starts_with('.') && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !ok {
            return Err(format!("`{}` is not a plain `.tato` file name", name));
        }
        *src = src.trim_matches('\n').to_string() + "\n";
    }
    Ok(Reply { concepts, files })
}

/// Check every file and run its tests. Err holds what a human (or the model, on a retry) needs to see.
pub fn verify(reply: &Reply) -> Result<(), String> {
    let mut problems = Vec::new();
    for (file, src) in &reply.files {
        let (items, diags) = crate::check_source(src);
        if !diags.is_empty() {
            problems.extend(diags.iter().map(|d| render_human(d, file, src)));
            continue;
        }
        let results = crate::run_tests(src, &items.unwrap());
        if results.is_empty() {
            problems.push(format!("{}: no `test` blocks; a program without tests is not accepted", file));
        }
        for r in results {
            if let Err(d) = &r.result {
                problems.push(format!("test \"{}\" FAILED\n{}", r.name, render_human(d, file, src)));
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// The prompt a live model gets: the rant, the reply format and the grammar.
pub fn prompt(rant: &str) -> String {
    format!(
        "You turn a rambling description into precise expert concepts and a small program in the tato language.\n\
         Reply in exactly this format and nothing else:\n\
         concept: <Name> | <one-line gloss>      (one line per concept, before any file)\n\
         --- file main.tato\n\
         <the program: types, machines, rules, pure functions with contracts, and `test` blocks; it must pass `tato check` and `tato test` unedited>\n\n\
         The tato grammar:\n{}\n\nThe rant:\n{}\n",
        crate::grammar::export("ebnf").unwrap_or_default(),
        rant
    )
}

/// What `tato yap` prints on stdout.
pub fn render(reply: &Reply) -> String {
    let mut out = String::from("concepts:\n");
    for c in &reply.concepts {
        out.push_str(&format!("  {}: {}\n", c.name, c.gloss));
    }
    for (name, src) in &reply.files {
        out.push_str(&format!("\n{}{}\n{}", FILE_MARK, name, src));
    }
    out
}
