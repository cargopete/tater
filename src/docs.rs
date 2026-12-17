//! Runnable docs: every fenced `tato` block in a Markdown file is its own program.
//!
//! The info string after `tato` is a marker: `tato skip` leaves the block alone, `tato E0104` says the block
//! demonstrates that error and must produce it. Blocks that are not tagged `tato` (`sh`, `json`, ...) are ignored.

use crate::diag::Diag;

/// What a block promises.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    /// Must check clean.
    Clean,
    /// Not run.
    Skip,
    /// Must produce this diagnostic code.
    Code(String),
}

#[derive(Debug, Clone)]
pub struct Block {
    /// 1-based line of the first line of code (the line after the opening fence).
    pub line: usize,
    pub mark: Mark,
    /// The code padded with blank lines in front, so a line in this text is the same line in the Markdown file.
    pub src: String,
}

/// True for the file names `tato check` and `tato test` treat as Markdown.
pub fn is_markdown(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with(".md") || p.ends_with(".markdown")
}

fn fence(line: &str) -> Option<(usize, usize, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let t = &line[indent..];
    let ch = t.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let n = t.chars().take_while(|c| *c == ch).count();
    (n >= 3).then(|| (indent, n, t[n..].trim()))
}

/// Parses the marker of a `tato` info string. `Err` carries the offending word.
fn mark(info: &str) -> Result<Option<Mark>, String> {
    let mut words = info.split_whitespace();
    if words.next() != Some("tato") {
        return Ok(None);
    }
    match words.next() {
        None => Ok(Some(Mark::Clean)),
        Some("skip") => Ok(Some(Mark::Skip)),
        Some(c) if c.len() == 5 && c.starts_with('E') && c[1..].bytes().all(|b| b.is_ascii_digit()) => Ok(Some(Mark::Code(c.to_string()))),
        Some(other) => Err(other.to_string()),
    }
}

/// Every `tato` block in the file, in order. A block with an unknown marker is an error naming its line.
pub fn blocks(md: &str) -> Result<Vec<Block>, (usize, String)> {
    let mut out = vec![];
    let mut open: Option<Open> = None;
    for (i, line) in md.lines().enumerate() {
        let no = i + 1;
        match &mut open {
            None => {
                if let Some((indent, n, info)) = fence(line) {
                    let ch = line.trim_start().chars().next().unwrap();
                    let m = mark(info).map_err(|w| (no, format!("unknown marker `{}` after `tato`; use `tato skip` or `tato E0104`", w)))?;
                    open = Some((n, ch, indent, m, vec![], no + 1));
                }
            }
            Some((n, ch, indent, _, body, _)) => {
                if let Some((_, k, info)) = fence(line) {
                    if info.is_empty() && k >= *n && line.trim_start().starts_with(*ch) {
                        let (_, _, _, m, body, first) = open.take().unwrap();
                        if let Some(mark) = m {
                            let mut src = "\n".repeat(first - 1);
                            src.push_str(&body.join("\n"));
                            src.push('\n');
                            out.push(Block { line: first, mark, src });
                        }
                        continue;
                    }
                }
                let cut = line.len() - line.trim_start_matches(' ').len();
                body.push(&line[cut.min(*indent)..]);
            }
        }
    }
    Ok(out)
}

/// A fence that is open while scanning: its length, character, indent, marker, body so far, and first code line.
type Open<'a> = (usize, char, usize, Option<Mark>, Vec<&'a str>, usize);

/// How one block fared.
pub struct Outcome {
    pub block: Block,
    /// Diagnostics that make the block fail: any, for a clean block; none matching, for a marked one.
    pub problems: Vec<Diag>,
    /// For a block that names a code and does not produce it.
    pub missing: Option<String>,
    pub items: Option<Vec<crate::ast::Item>>,
}

impl Outcome {
    pub fn ok(&self) -> bool {
        self.problems.is_empty() && self.missing.is_none()
    }
}

/// Checks every runnable block. `Skip` blocks are left out.
pub fn check(blocks: Vec<Block>) -> Vec<Outcome> {
    blocks
        .into_iter()
        .filter(|b| b.mark != Mark::Skip)
        .map(|block| {
            let (items, diags) = crate::check_source(&block.src);
            let (problems, missing) = match &block.mark {
                Mark::Code(c) if diags.iter().any(|d| d.code == c) => (vec![], None),
                Mark::Code(c) => (diags, Some(c.clone())),
                _ => (diags, None),
            };
            Outcome { block, problems, missing, items }
        })
        .collect()
}
