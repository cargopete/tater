//! File-based checking. Resolve imports before parsing so the rest of the language
//! can use fully qualified names as ordinary symbols, retaining source spans.
use crate::ast::{Item, TypeBody};
use crate::diag::{Diag, Span};
use crate::lexer::{lex, Tok, Token};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Cache {
    clean: HashMap<String, u64>,
    pub hits: usize,
    pub checks: usize,
}

#[derive(Default)]
pub struct Project {
    pub source: String,
    pub items: Vec<Item>,
    pub modules: BTreeMap<String, Module>,
    pub files: SourceMap,
}

#[derive(Default)]
pub struct SourceMap {
    offsets: Vec<(usize, PathBuf)>,
}

pub struct Module {
    pub imports: Vec<String>,
    pub public: BTreeSet<String>,
    hash: u64,
    dependencies: BTreeSet<String>,
    range: std::ops::Range<usize>,
}

#[derive(Debug)]
pub struct Failure {
    pub path: PathBuf,
    pub source: String,
    pub diagnostics: Vec<Diag>,
}

pub fn is_project(src: &str) -> bool {
    src.split_whitespace().any(|word| word == "pub" || word == "use")
        && lex(src).is_ok_and(|tokens| {
            tokens.windows(2).any(|pair| {
                matches!((&pair[0].tok, &pair[1].tok),
            (Tok::Ident(s), Tok::Kw("fn" | "tool" | "type" | "machine")) if s == "pub")
            }) || matches!(&tokens[0].tok, Tok::Ident(s) if s == "use")
        })
}

impl Cache {
    /// Keep a cache across edits. Only successful checks are reusable.
    pub fn check(&mut self, entry: &Path, source: String) -> Result<Project, Failure> {
        let root = entry.parent().unwrap_or(Path::new("."));
        let name = entry.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let mut project = Project::default();
        let mut loader = Loader { root, stack: vec![], project: &mut project, cache: self };
        loader.visit(name, entry.to_owned(), source)?;
        Ok(project)
    }
}

struct Loader<'a> {
    root: &'a Path,
    stack: Vec<String>,
    project: &'a mut Project,
    cache: &'a mut Cache,
}

fn error(span: Span, message: impl Into<String>) -> Diag {
    Diag::new("E0101", span, message)
}

impl Loader<'_> {
    fn visit(&mut self, name: String, path: PathBuf, source: String) -> Result<(), Failure> {
        let entry = self.stack.is_empty();
        self.stack.push(name.clone());
        let fail = |d| Failure { path: path.clone(), source: source.clone(), diagnostics: vec![d] };
        let mut tokens = lex(&source).map_err(fail)?;
        let mut imports = Vec::new();
        let mut dependencies = BTreeSet::new();
        let mut hash = DefaultHasher::new();
        (entry, &name, &source).hash(&mut hash);
        let mut i = 0;
        while matches!(&tokens[i].tok, Tok::Ident(s) if s == "use") {
            let span = tokens[i].span;
            i += 1;
            let mut parts = vec![];
            loop {
                let Tok::Ident(part) = &tokens[i].tok else {
                    return Err(fail(error(tokens[i].span, "expected a module name after use or dot")));
                };
                parts.push(part.clone());
                i += 1;
                if tokens[i].tok != Tok::Punct(".") {
                    break;
                }
                i += 1;
            }
            if tokens[i].tok == Tok::Punct(";") {
                i += 1;
            }
            let dep = parts.join(".");
            if let Some(start) = self.stack.iter().position(|s| s == &dep) {
                let cycle = self.stack[start..].join(" -> ");
                return Err(fail(error(span, format!("import cycle: {cycle} -> {dep}"))));
            }
            if !self.project.modules.contains_key(&dep) {
                let file = if parts[0] == "std" && parts.len() > 1 {
                    let std = std::env::var_os("TATO_STD").map(PathBuf::from).unwrap_or_else(|| self.root.join("std"));
                    std.join(parts[1..].join("/")).with_extension("tato")
                } else {
                    self.root.join(parts.join("/")).with_extension("tato")
                };
                let text = std::fs::read_to_string(&file).map_err(|e| fail(error(span, format!("cannot import {dep} ({}): {e}", file.display()))))?;
                self.visit(dep.clone(), file, text)?;
            }
            let module = &self.project.modules[&dep];
            module.hash.hash(&mut hash);
            dependencies.extend(module.dependencies.iter().cloned());
            dependencies.insert(dep.clone());
            imports.push(dep);
        }
        tokens.drain(..i);
        let base = self.project.source.len();
        self.project.files.offsets.push((base, path.clone()));
        self.project.source.push_str(&source);
        self.project.source.push('\n');
        for t in &mut tokens {
            t.span.start += base;
            t.span.end += base;
        }
        let project = &mut self.project;
        let (items, public) =
            project.resolve(tokens, &imports, (!entry).then_some(name.as_str())).map_err(|d| project.files.failure(&project.source, vec![d]))?;
        let hash = hash.finish();
        if self.cache.clean.get(&name) == Some(&hash) {
            self.cache.hits += 1;
        } else {
            self.cache.checks += 1;
            let mut scope = Vec::new();
            for dep in &dependencies {
                scope.extend_from_slice(&project.items[project.modules[dep].range.clone()]);
            }
            let imported = scope.len();
            scope.extend_from_slice(&items);
            let (errors, _) = crate::check::check_module(&project.source, &scope, imported);
            if !errors.is_empty() {
                return Err(project.files.failure(&project.source, errors));
            }
            self.cache.clean.insert(name.clone(), hash);
        }
        let start = project.items.len();
        project.items.extend(items);
        project.modules.insert(name, Module { imports, public, hash, dependencies, range: start..project.items.len() });
        self.stack.pop();
        Ok(())
    }
}

impl SourceMap {
    pub fn failure(&self, source: &str, mut diagnostics: Vec<Diag>) -> Failure {
        let (base, path) = self.offsets.iter().rev().find(|(b, _)| *b <= diagnostics[0].span.start).unwrap();
        let end = self.offsets.iter().find(|(b, _)| b > base).map_or(source.len(), |(b, _)| *b) - 1;
        let local = |s: &Span| s.start >= *base && s.end <= end;
        let shift = |s: &mut Span| {
            s.start -= base;
            s.end -= base;
        };
        diagnostics.retain(|d| local(&d.span));
        for d in &mut diagnostics {
            shift(&mut d.span);
            d.notes.retain(|(_, s)| local(s));
            for (_, s) in &mut d.notes {
                shift(s);
            }
            d.fixes.retain(|f| f.edits.iter().all(|e| local(&e.span)));
            for edit in d.fixes.iter_mut().flat_map(|f| &mut f.edits) {
                shift(&mut edit.span);
            }
        }
        Failure { path: path.clone(), source: source[*base..end].to_owned(), diagnostics }
    }
}

impl Project {
    fn resolve(&self, tokens: Vec<Token>, imports: &[String], namespace: Option<&str>) -> Result<(Vec<Item>, BTreeSet<String>), Diag> {
        let mut public = BTreeSet::new();
        let mut out = vec![];
        let mut i = 0;
        while i < tokens.len() {
            let mut t = tokens[i].clone();
            if let Tok::Ident(first) = &t.tok {
                if first == "pub" && matches!(tokens[i + 1].tok, Tok::Kw("fn" | "tool" | "type" | "machine")) {
                    if let Tok::Ident(n) | Tok::UIdent(n) = &tokens[i + 2].tok {
                        public.insert(n.clone());
                    }
                    i += 1;
                    continue;
                }
                let mut prefix = first.clone();
                let mut found = None;
                let mut j = i;
                while tokens[j + 1].tok == Tok::Punct(".") {
                    let (Tok::Ident(member) | Tok::UIdent(member)) = &tokens[j + 2].tok else { break };
                    if imports.contains(&prefix) {
                        found = Some((prefix.clone(), member, j + 2));
                    }
                    prefix.push('.');
                    prefix.push_str(member);
                    j += 2;
                }
                if let Some((module, member, last)) = found {
                    t.span = t.span.to(tokens[last].span);
                    if !self.modules[&module].public.contains(member) {
                        return Err(error(t.span, format!("{module}.{member} is private or undefined in {module}")));
                    }
                    let name = format!("{module}.{member}");
                    t.tok = if matches!(tokens[last].tok, Tok::Ident(_)) { Tok::Ident(name) } else { Tok::UIdent(name) };
                    i = last;
                }
            }
            out.push(t);
            i += 1;
        }
        let parse = |tokens| crate::parser::parse_tokens(&self.source, tokens);
        let Some(ns) = namespace else { return Ok((parse(out)?, public)) };
        // Collect forward declarations before binding local references.
        let mut functions = BTreeSet::new();
        let mut types = BTreeSet::new();
        for item in parse(out.clone())? {
            match item {
                Item::Fn(f) => {
                    functions.insert(f.name);
                }
                Item::Type(t) => {
                    if let TypeBody::Sum(variants) = t.body {
                        for v in variants {
                            if public.contains(&t.name) {
                                public.insert(v.name.clone());
                            }
                            types.insert(v.name);
                        }
                    }
                    types.insert(t.name);
                }
                Item::Machine(m) => {
                    for (state, _) in m.states {
                        if public.contains(&m.name) {
                            public.insert(state.clone());
                        }
                        types.insert(state);
                    }
                    types.insert(m.name);
                }
                _ => {}
            }
        }
        for i in 0..out.len() {
            let declaration = i > 0 && matches!(out[i - 1].tok, Tok::Kw("fn" | "tool"));
            let call = i > 0 && out[i - 1].tok != Tok::Punct(".") && out.get(i + 1).is_some_and(|t| t.tok == Tok::Punct("("));
            match &mut out[i].tok {
                Tok::Ident(n) if (declaration || call) && functions.contains(n) => *n = format!("{ns}.{n}"),
                Tok::UIdent(n) if types.contains(n) => *n = format!("{ns}.{n}"),
                _ => {}
            }
        }
        Ok((parse(out)?, public))
    }
}
