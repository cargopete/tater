//! A GBNF reader, matcher and generator that shares no code with src/grammar.rs. It matches the way llama.cpp does,
//! with a set of pushdown stacks advanced one character at a time.

use super::Rng;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
enum El {
    /// One character in (or, if negated, outside) the ranges.
    Char(Vec<(char, char)>, bool),
    Rule(usize),
    End,
}

pub struct Gbnf {
    code: Vec<El>,
    /// rule -> where each of its alternatives starts in `code`
    alts: Vec<Vec<usize>>,
    names: HashMap<String, usize>,
    /// rule -> the height of its shortest derivation
    height: Vec<usize>,
    /// Interned stacks: (next element, stack below). Stack 0 is empty, which accepts.
    stacks: Vec<(usize, usize)>,
    ids: HashMap<(usize, usize), usize>,
    closed: HashMap<usize, Vec<usize>>,
}

impl Gbnf {
    pub fn new(src: &str) -> Gbnf {
        let mut g = Gbnf {
            code: vec![],
            alts: vec![],
            names: HashMap::new(),
            height: vec![],
            stacks: vec![(usize::MAX, 0)],
            ids: HashMap::new(),
            closed: HashMap::new(),
        };
        for line in src.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
            let (name, body) = line.split_once(" ::= ").expect("one rule per line");
            let r = g.named(name);
            let mut p = Reader { s: body.chars().collect(), i: 0 };
            let alts = p.alternatives(&mut g);
            assert_eq!(p.i, p.s.len(), "cannot read rule {} at column {}", name, p.i);
            assert!(g.alts[r].is_empty(), "rule {} is defined twice", name);
            g.define(r, alts);
        }
        for (n, &r) in &g.names {
            assert!(!g.alts[r].is_empty(), "rule {} is not defined", n);
        }
        g.measure();
        g
    }

    fn named(&mut self, name: &str) -> usize {
        if let Some(&r) = self.names.get(name) {
            return r;
        }
        let r = self.fresh();
        self.names.insert(name.to_string(), r);
        r
    }

    fn fresh(&mut self) -> usize {
        self.alts.push(vec![]);
        self.alts.len() - 1
    }

    fn define(&mut self, r: usize, alts: Vec<Vec<El>>) {
        for a in alts {
            self.alts[r].push(self.code.len());
            self.code.extend(a);
            self.code.push(El::End);
        }
    }

    fn measure(&mut self) {
        self.height = vec![usize::MAX; self.alts.len()];
        loop {
            let mut changed = false;
            for r in 0..self.alts.len() {
                let h = self.alts[r].iter().map(|&a| self.alt_height(a)).min().unwrap();
                changed |= h < self.height[r];
                self.height[r] = h.min(self.height[r]);
            }
            if !changed {
                return;
            }
        }
    }

    fn alt_height(&self, start: usize) -> usize {
        let body = self.code[start..].iter().take_while(|e| !matches!(e, El::End));
        body.map(|e| if let El::Rule(r) = e { self.height[*r].saturating_add(1) } else { 0 }).max().unwrap_or(0)
    }

    fn stack(&mut self, next: usize, below: usize) -> usize {
        if matches!(self.code[next], El::End) {
            return below;
        }
        *self.ids.entry((next, below)).or_insert_with(|| {
            self.stacks.push((next, below));
            self.stacks.len() - 1
        })
    }

    /// The stacks reachable without reading a character, with a character (or nothing) on top.
    fn close(&mut self, id: usize) -> Vec<usize> {
        if let Some(c) = self.closed.get(&id) {
            return c.clone();
        }
        let (mut todo, mut seen, mut out) = (vec![id], HashSet::new(), vec![]);
        while let Some(s) = todo.pop() {
            if !seen.insert(s) {
                continue;
            }
            let (next, below) = self.stacks[s];
            match self.code.get(next).cloned() {
                Some(El::Rule(r)) => {
                    let after = self.stack(next + 1, below);
                    for a in self.alts[r].clone() {
                        let s = self.stack(a, after);
                        todo.push(s);
                    }
                }
                _ => out.push(s),
            }
        }
        self.closed.insert(id, out.clone());
        out
    }

    pub fn start(&mut self) -> Vec<usize> {
        let alts = self.alts[self.names["root"]].clone();
        alts.into_iter()
            .flat_map(|a| {
                let s = self.stack(a, 0);
                self.close(s)
            })
            .collect()
    }

    /// The stacks left after reading `c`. None left means no derivation can go on.
    pub fn step(&mut self, state: &[usize], c: char) -> Vec<usize> {
        let mut next = vec![];
        for &s in state {
            let (at, below) = self.stacks[s];
            if let Some(El::Char(ranges, negated)) = self.code.get(at) {
                if ranges.iter().any(|&(a, b)| a <= c && c <= b) != *negated {
                    let s = self.stack(at + 1, below);
                    next.extend(self.close(s));
                }
            }
        }
        next.sort();
        next.dedup();
        next
    }

    pub fn accepts(&self, state: &[usize]) -> bool {
        state.contains(&0)
    }

    /// The byte at which no derivation can go on, or `None` if `text` is in the language.
    pub fn reject(&mut self, text: &str) -> Option<usize> {
        let mut state = self.start();
        for (i, c) in text.char_indices() {
            state = self.step(&state, c);
            if state.is_empty() {
                return Some(i);
            }
        }
        if self.accepts(&state) {
            None
        } else {
            Some(text.len())
        }
    }

    /// A random derivation that heads for the shortest way out after `size` bytes.
    pub fn generate(&self, rng: &mut Rng, size: usize) -> String {
        let mut out = String::new();
        self.derive(self.names["root"], rng, size, &mut out);
        out
    }

    fn derive(&self, r: usize, rng: &mut Rng, size: usize, out: &mut String) {
        let start = match out.len() < size {
            true => *rng.pick(&self.alts[r]),
            false => *self.alts[r].iter().min_by_key(|&&a| self.alt_height(a)).unwrap(),
        };
        for e in self.code[start..].iter().take_while(|e| !matches!(e, El::End)) {
            match e {
                El::Rule(r) => self.derive(*r, rng, size, out),
                El::Char(ranges, false) => {
                    let (a, b) = *rng.pick(ranges);
                    out.push(char::from_u32(a as u32 + rng.below(b as usize - a as usize + 1) as u32).unwrap());
                }
                El::Char(ranges, true) => {
                    let any: Vec<char> = (' '..='~').chain("é→\t".chars()).filter(|c| !ranges.iter().any(|(a, b)| a <= c && c <= b)).collect();
                    out.push(*rng.pick(&any));
                }
                El::End => unreachable!(),
            }
        }
    }
}

struct Reader {
    s: Vec<char>,
    i: usize,
}

impl Reader {
    fn blanks(&mut self) {
        while self.s.get(self.i) == Some(&' ') {
            self.i += 1;
        }
    }

    fn alternatives(&mut self, g: &mut Gbnf) -> Vec<Vec<El>> {
        let mut alts = vec![self.sequence(g)];
        while self.s.get(self.i) == Some(&'|') {
            self.i += 1;
            alts.push(self.sequence(g));
        }
        alts
    }

    fn sequence(&mut self, g: &mut Gbnf) -> Vec<El> {
        let mut out = vec![];
        loop {
            self.blanks();
            let item = match self.s.get(self.i) {
                None | Some('|') | Some(')') => return out,
                Some('(') => {
                    self.i += 1;
                    let alts = self.alternatives(g);
                    self.i += 1;
                    let r = g.fresh();
                    g.define(r, alts);
                    vec![El::Rule(r)]
                }
                Some('"') => {
                    self.i += 1;
                    let mut v = vec![];
                    while self.s[self.i] != '"' {
                        let c = self.character();
                        v.push(El::Char(vec![(c, c)], false));
                    }
                    self.i += 1;
                    v
                }
                Some('[') => {
                    self.i += 1;
                    let negated = self.s[self.i] == '^';
                    self.i += negated as usize;
                    let mut ranges = vec![];
                    while self.s[self.i] != ']' {
                        let a = self.character();
                        let range = self.s[self.i] == '-' && self.s[self.i + 1] != ']';
                        self.i += range as usize;
                        ranges.push((a, if range { self.character() } else { a }));
                    }
                    self.i += 1;
                    vec![El::Char(ranges, negated)]
                }
                Some(c) => {
                    assert!(c.is_ascii_alphabetic(), "unexpected `{}`", c);
                    let start = self.i;
                    while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '-') {
                        self.i += 1;
                    }
                    let name: String = self.s[start..self.i].iter().collect();
                    vec![El::Rule(g.named(&name))]
                }
            };
            let (min, max) = self.repeat();
            for _ in 0..min {
                out.extend(item.clone());
            }
            match max {
                None => {
                    let r = g.fresh();
                    let again = item.into_iter().chain([El::Rule(r)]).collect();
                    g.define(r, vec![again, vec![]]);
                    out.push(El::Rule(r));
                }
                Some(max) => {
                    let mut tail: Vec<El> = vec![];
                    for _ in min..max {
                        let r = g.fresh();
                        g.define(r, vec![item.iter().cloned().chain(tail).collect(), vec![]]);
                        tail = vec![El::Rule(r)];
                    }
                    out.extend(tail);
                }
            }
        }
    }

    fn repeat(&mut self) -> (usize, Option<usize>) {
        let (min, max) = match self.s.get(self.i) {
            Some('?') => (0, Some(1)),
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('{') => {
                let close = self.i + self.s[self.i..].iter().position(|c| *c == '}').unwrap();
                let text: String = self.s[self.i + 1..close].iter().collect();
                self.i = close;
                let (a, b) = text.split_once(',').unwrap_or((&text, &text));
                (a.parse().unwrap(), Some(b.parse().unwrap()))
            }
            _ => return (1, Some(1)),
        };
        self.i += 1;
        (min, max)
    }

    fn character(&mut self) -> char {
        let c = self.s[self.i];
        self.i += 1;
        if c != '\\' {
            return c;
        }
        self.i += 1;
        match self.s[self.i - 1] {
            'n' => '\n',
            't' => '\t',
            c => c,
        }
    }
}
