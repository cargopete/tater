//! Shared by the grammar and fix-it tests.
#![allow(dead_code)]

pub mod gbnf;

use std::fs;
use std::path::{Path, PathBuf};
use tato::lexer::{lex, Tok};

pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Every `.tato` file under `dir`, recursively and in a fixed order.
pub fn programs(dir: &str) -> Vec<(String, String)> {
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "tato") {
                out.push(p);
            }
        }
    }
    let mut v = vec![];
    walk(&root().join(dir), &mut v);
    v.sort();
    v.into_iter().map(|p| (p.strip_prefix(root()).unwrap().display().to_string(), fs::read_to_string(&p).unwrap())).collect()
}

/// xorshift64*: the fuzz tests need a repeatable sequence, not a good one.
pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
    }
    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len())]
    }
}

/// The text of every token, and whether it opens a line in the source.
pub fn token_texts(src: &str) -> Vec<String> {
    let toks = lex(src).unwrap();
    toks.iter().filter(|t| t.tok != Tok::Eof).map(|t| src[t.span.start..t.span.end].to_string()).collect()
}
