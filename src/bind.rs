//! `tato bind`: generate tato `extern fn` and type declarations from annotated Rust, and Rust structs and
//! enums with serde derives from tato types.
//!
//! Rust items are selected with `#[tato]` (also written `#[tato::export]`). Supported Rust types map
//! explicitly: `i64` -> `Int`, `String`/`&str` -> `Text`, `bool` -> `Bool`, `()` -> `Unit`,
//! `Vec<T>` -> `List<T>`, `Option<T>` -> `Option<T>`, `Result<T, E>` -> `Result<T, E>`, and user types
//! annotated with `#[tato]` keep their name. Any other type is an error at its location; nothing is
//! mapped to `Text` by default.

use crate::ast::*;
use proc_macro2::Span as PSpan;
use quote::ToTokens;
use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use syn::spanned::Spanned;
use syn::{Attribute, Fields, FnArg, GenericArgument, Lit, Meta, Pat, PathArguments, ReturnType, Type};

/// One error, with a source location: `file:line:col: message`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BindError {
    pub file: String,
    pub line: usize,
    pub col: usize,
    pub message: String,
}

impl fmt::Display for BindError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}:{}:{}: {}", self.file, self.line, self.col, self.message)
    }
}

impl BindError {
    fn at(file: &str, span: PSpan, message: impl Into<String>) -> BindError {
        let s = span.start();
        BindError { file: file.to_string(), line: s.line, col: s.column + 1, message: message.into() }
    }
}

/// Rust source file(s) or a crate directory -> tato declarations.
pub fn rust_to_tato(input: &Path) -> Result<String, Vec<BindError>> {
    let mut files = rust_files(input).map_err(|e| vec![BindError { file: input.display().to_string(), line: 1, col: 1, message: e }])?;
    files.sort();
    let mut parsed = vec![];
    let mut errors = vec![];
    for path in files {
        let name = path.display().to_string();
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                errors.push(BindError { file: name, line: 1, col: 1, message: format!("cannot read: {}", e) });
                continue;
            }
        };
        match syn::parse_file(&text) {
            Ok(ast) => parsed.push(Parsed { name, ast }),
            Err(e) => errors.push(BindError::at(&name, e.span(), format!("Rust parse error: {}", e))),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    // Collect the annotated type names first, so forward references and cross-file references resolve.
    let mut types = BTreeSet::new();
    for p in &parsed {
        for item in &p.ast.items {
            let (name, span) = match item {
                syn::Item::Struct(s) if annotated(&s.attrs) => (&s.ident, s.ident.span()),
                syn::Item::Enum(e) if annotated(&e.attrs) => (&e.ident, e.ident.span()),
                _ => continue,
            };
            if !types.insert(name.to_string()) {
                errors.push(BindError::at(&p.name, span, format!("type `{}` is annotated with #[tato] more than once", name)));
            }
        }
    }
    let mut out_types = vec![];
    let mut out_fns = vec![];
    for p in &parsed {
        let mut m = Mapper { file: &p.name, types: &types, errors: &mut errors };
        for item in &p.ast.items {
            match item {
                syn::Item::Struct(s) if annotated(&s.attrs) => {
                    if let Some(t) = m.struct_decl(s) {
                        out_types.push(t);
                    }
                }
                syn::Item::Enum(e) if annotated(&e.attrs) => {
                    if let Some(t) = m.enum_decl(e) {
                        out_types.push(t);
                    }
                }
                syn::Item::Fn(f) if annotated(&f.attrs) => {
                    if let Some(t) = m.extern_decl(f) {
                        out_fns.push(t);
                    }
                }
                syn::Item::Trait(t) if annotated(&t.attrs) => m.unsupported(&p.name, t.ident.span(), "trait"),
                syn::Item::Union(u) if annotated(&u.attrs) => m.unsupported(&p.name, u.ident.span(), "union"),
                syn::Item::Type(t) if annotated(&t.attrs) => m.unsupported(&p.name, t.ident.span(), "type alias"),
                syn::Item::Impl(i) if i.attrs.iter().any(annotated_one) => m.unsupported(&p.name, i.impl_token.span, "impl block"),
                _ => {}
            }
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut out = String::new();
    for t in out_types {
        out.push_str(&t);
    }
    for f in out_fns {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        out.push_str(&f);
    }
    Ok(out)
}

/// tato source -> Rust structs and enums with serde derives.
pub fn tato_to_rust(src: &str, file: &str) -> Result<String, Vec<BindError>> {
    let (items, diags) = crate::check_source(src);
    if !diags.is_empty() {
        let lm = crate::diag::LineMap::new(src);
        return Err(diags
            .into_iter()
            .map(|d| {
                let (line, col) = lm.line_col(d.span.start);
                BindError { file: file.to_string(), line, col, message: format!("{}: {}", d.code, d.message) }
            })
            .collect());
    }
    let items = items.unwrap_or_default();
    let mut out = String::from("// Generated by `tato bind --to rust`. Do not edit.\nuse serde::{Deserialize, Serialize};\n");
    for it in &items {
        match it {
            Item::Type(t) => {
                out.push('\n');
                rust_docs(&mut out, &t.doc);
                match &t.body {
                    TypeBody::Record(fs) => {
                        out.push_str("#[derive(Debug, Clone, Serialize, Deserialize)]\n");
                        out.push_str(&format!("pub struct {} {{\n", rust_ident(&t.name)));
                        for f in fs {
                            rust_docs(&mut out, &[]);
                            if f.ty.name == "Option" {
                                out.push_str("    #[serde(default)]\n");
                            }
                            out.push_str(&format!("    pub {}: {},\n", rust_ident(&f.name), rust_type(&f.ty)));
                        }
                        out.push_str("}\n");
                    }
                    TypeBody::Sum(vs) => {
                        out.push_str("#[derive(Debug, Clone, Serialize, Deserialize)]\n");
                        out.push_str(&format!("pub enum {} {{\n", rust_ident(&t.name)));
                        for v in vs {
                            if v.fields.is_empty() {
                                out.push_str(&format!("    {},\n", rust_ident(&v.name)));
                            } else {
                                let fs: Vec<String> = v.fields.iter().map(rust_type).collect();
                                out.push_str(&format!("    {}({}),\n", rust_ident(&v.name), fs.join(", ")));
                            }
                        }
                        out.push_str("}\n");
                    }
                }
            }
            Item::Machine(m) => {
                out.push('\n');
                rust_docs(&mut out, &m.doc);
                out.push_str("#[derive(Debug, Clone, Serialize, Deserialize)]\n");
                out.push_str(&format!("pub enum {} {{\n", rust_ident(&m.name)));
                for (s, _) in &m.states {
                    out.push_str(&format!("    {},\n", rust_ident(s)));
                }
                out.push_str("}\n");
            }
            _ => {}
        }
    }
    Ok(out)
}

fn rust_type(t: &TypeExpr) -> String {
    match t.name.as_str() {
        "Int" => "i64".into(),
        "Text" => "String".into(),
        "Bool" => "bool".into(),
        "Unit" => "()".into(),
        "List" => format!("Vec<{}>", rust_type(&t.args[0])),
        "Option" => format!("Option<{}>", rust_type(&t.args[0])),
        "Result" => format!("Result<{}, {}>", rust_type(&t.args[0]), rust_type(&t.args[1])),
        n => rust_ident(n),
    }
}

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop",
    "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where",
    "while", "abstract", "become", "box", "do", "final", "macro", "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
];

fn rust_ident(name: &str) -> String {
    if RUST_KEYWORDS.contains(&name) && name != "self" && name != "Self" && name != "super" && name != "crate" {
        format!("r#{}", name)
    } else if name == "self" || name == "Self" || name == "super" || name == "crate" {
        format!("{}_", name)
    } else {
        name.to_string()
    }
}

fn rust_docs(out: &mut String, doc: &[String]) {
    for d in doc {
        out.push_str(&format!("/// {}\n", d.trim()));
    }
}

fn rust_files(input: &Path) -> Result<Vec<PathBuf>, String> {
    if input.is_file() {
        return Ok(vec![input.to_path_buf()]);
    }
    if !input.is_dir() {
        return Err(format!("no such file or directory: {}", input.display()));
    }
    let root = if input.join("Cargo.toml").is_file() && input.join("src").is_dir() { input.join("src") } else { input.to_path_buf() };
    let mut out = vec![];
    walk(&root, &mut out)?;
    if out.is_empty() {
        return Err(format!("no Rust source files under {}", input.display()));
    }
    Ok(out)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let mut entries: Vec<PathBuf> =
        std::fs::read_dir(dir).map_err(|e| format!("cannot read {}: {}", dir.display(), e))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_dir() {
            if matches!(name, "target" | ".git" | "node_modules") {
                continue;
            }
            walk(&p, out)?;
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
    Ok(())
}

struct Parsed {
    name: String,
    ast: syn::File,
}

fn annotated_one(a: &Attribute) -> bool {
    let segments: Vec<String> = a.path().segments.iter().map(|s| s.ident.to_string()).collect();
    segments.first().is_some_and(|s| s == "tato")
}

fn annotated(attrs: &[Attribute]) -> bool {
    attrs.iter().any(annotated_one)
}

fn doc_lines(attrs: &[Attribute]) -> Vec<String> {
    let mut out = vec![];
    for a in attrs {
        if !a.path().is_ident("doc") {
            continue;
        }
        if let Meta::NameValue(nv) = &a.meta {
            if let syn::Expr::Lit(el) = &nv.value {
                if let Lit::Str(s) = &el.lit {
                    for line in s.value().lines() {
                        out.push(line.trim().to_string());
                    }
                }
            }
        }
    }
    out
}

fn write_docs(out: &mut String, doc: &[String]) {
    for d in doc {
        out.push_str(&format!("/// {}\n", d.trim()));
    }
}

struct Mapper<'a> {
    file: &'a str,
    types: &'a BTreeSet<String>,
    errors: &'a mut Vec<BindError>,
}

impl Mapper<'_> {
    fn err(&mut self, span: PSpan, msg: impl Into<String>) {
        self.errors.push(BindError::at(self.file, span, msg));
    }

    fn unsupported(&mut self, file: &str, span: PSpan, what: &str) {
        self.errors.push(BindError::at(file, span, format!("`#[tato]` on {} is not supported", what)));
    }

    fn type_name(&mut self, ty: &Type) -> Option<String> {
        match ty {
            Type::Group(g) => self.type_name(&g.elem),
            Type::Paren(p) => self.type_name(&p.elem),
            Type::Tuple(t) if t.elems.is_empty() => Some("Unit".into()),
            Type::Reference(r) if r.mutability.is_none() => {
                if let Type::Path(p) = r.elem.as_ref() {
                    if p.qself.is_none()
                        && p.path.segments.last().is_some_and(|s| s.ident == "str")
                        && p.path.segments.last().is_some_and(|s| matches!(s.arguments, PathArguments::None))
                    {
                        return Some("Text".into());
                    }
                }
                self.err(r.and_token.span, format!("unsupported Rust type `{}`", ty.to_token_stream()));
                None
            }
            Type::Path(p) if p.qself.is_none() => {
                let Some(seg) = p.path.segments.last() else {
                    self.err(ty.span(), format!("unsupported Rust type `{}`", ty.to_token_stream()));
                    return None;
                };
                let name = seg.ident.to_string();
                let args = self.generic_args(seg)?;
                let mapped: Option<String> = match name.as_str() {
                    "i64" if args.is_empty() => Some("Int".into()),
                    "String" if args.is_empty() => Some("Text".into()),
                    "bool" if args.is_empty() => Some("Bool".into()),
                    "Vec" if args.len() == 1 => Some(format!("List<{}>", self.map_arg(&args[0], seg)?)),
                    "Option" if args.len() == 1 => Some(format!("Option<{}>", self.map_arg(&args[0], seg)?)),
                    "Result" if args.len() == 2 => {
                        let ok = self.map_arg(&args[0], seg)?;
                        let err = self.map_arg(&args[1], seg)?;
                        Some(format!("Result<{}, {}>", ok, err))
                    }
                    "i64" | "String" | "bool" | "Vec" | "Option" | "Result" => {
                        self.err(seg.ident.span(), format!("wrong number of type arguments for `{}` in `{}`", name, ty.to_token_stream()));
                        None
                    }
                    other => {
                        if !args.is_empty() {
                            self.err(
                                seg.ident.span(),
                                format!("unsupported Rust type `{}`: only Vec, Option and Result take type arguments", ty.to_token_stream()),
                            );
                            None
                        } else if self.types.contains(other) {
                            Some(other.to_string())
                        } else if other.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
                            self.err(seg.ident.span(), format!("unsupported Rust type `{}`", ty.to_token_stream()));
                            None
                        } else {
                            self.err(seg.ident.span(), format!("unknown Rust type `{}`: add `#[tato]` to its declaration", other));
                            None
                        }
                    }
                };
                mapped
            }
            _ => {
                self.err(ty.span(), format!("unsupported Rust type `{}`", ty.to_token_stream()));
                None
            }
        }
    }

    fn map_arg(&mut self, arg: &Type, _outer: &syn::PathSegment) -> Option<String> {
        self.type_name(arg)
    }

    fn generic_args(&mut self, seg: &syn::PathSegment) -> Option<Vec<Type>> {
        match &seg.arguments {
            PathArguments::None => Some(vec![]),
            PathArguments::AngleBracketed(ab) => {
                let mut out = vec![];
                for arg in &ab.args {
                    match arg {
                        GenericArgument::Type(t) => out.push(t.clone()),
                        other => {
                            self.err(other.span(), format!("unsupported Rust generic argument `{}`", other.to_token_stream()));
                            return None;
                        }
                    }
                }
                Some(out)
            }
            PathArguments::Parenthesized(p) => {
                self.err(p.paren_token.span.join(), format!("unsupported Rust type `{}`: function pointers are not supported", seg.ident));
                None
            }
        }
    }

    fn struct_decl(&mut self, s: &syn::ItemStruct) -> Option<String> {
        if !s.generics.params.is_empty() || s.generics.where_clause.is_some() {
            self.err(s.ident.span(), format!("`#[tato]` struct `{}` has generic parameters, which are not supported", s.ident));
            return None;
        }
        let Fields::Named(fields) = &s.fields else {
            self.err(s.ident.span(), format!("`#[tato]` struct `{}` must have named fields", s.ident));
            return None;
        };
        if fields.named.is_empty() {
            self.err(s.ident.span(), format!("`#[tato]` struct `{}` has no fields; tato records need at least one", s.ident));
            return None;
        }
        let mut fs = vec![];
        for f in &fields.named {
            let name = f.ident.as_ref().unwrap().to_string();
            let ty = match self.type_name(&f.ty) {
                Some(t) => t,
                None => continue,
            };
            fs.push((name, ty, doc_lines(&f.attrs)));
        }
        if fs.len() != fields.named.len() {
            return None;
        }
        let mut out = String::new();
        write_docs(&mut out, &doc_lines(&s.attrs));
        let rendered: Vec<String> = fs
            .iter()
            .map(|(n, t, d)| {
                let mut s = String::new();
                write_docs(&mut s, d);
                s.push_str(&format!("{}: {}", n, t));
                s
            })
            .collect();
        if rendered.iter().any(|r| r.contains('\n')) {
            out.push_str(&format!("type {} = {{\n", s.ident));
            for (n, t, d) in &fs {
                for line in d {
                    out.push_str(&format!("  /// {}\n", line));
                }
                out.push_str(&format!("  {}: {},\n", n, t));
            }
            out.push_str("}\n\n");
        } else {
            let plain: Vec<String> = fs.iter().map(|(n, t, _)| format!("{}: {}", n, t)).collect();
            out.push_str(&format!("type {} = {{ {} }}\n\n", s.ident, plain.join(", ")));
        }
        Some(out)
    }

    fn enum_decl(&mut self, e: &syn::ItemEnum) -> Option<String> {
        if !e.generics.params.is_empty() || e.generics.where_clause.is_some() {
            self.err(e.ident.span(), format!("`#[tato]` enum `{}` has generic parameters, which are not supported", e.ident));
            return None;
        }
        if e.variants.is_empty() {
            self.err(e.ident.span(), format!("`#[tato]` enum `{}` has no variants; tato sum types need at least one", e.ident));
            return None;
        }
        let mut vs = vec![];
        for v in &e.variants {
            if v.discriminant.is_some() {
                self.err(v.ident.span(), format!("`#[tato]` enum variant `{}` has a discriminant, which is not supported", v.ident));
                return None;
            }
            let fields: Vec<Type> = match &v.fields {
                Fields::Unit => vec![],
                Fields::Unnamed(u) => u.unnamed.iter().map(|f| f.ty.clone()).collect(),
                Fields::Named(_) => {
                    self.err(v.ident.span(), format!("`#[tato]` enum variant `{}` has named fields; tato variants take positional fields", v.ident));
                    return None;
                }
            };
            let mut tys = vec![];
            let mut ok = true;
            for t in &fields {
                match self.type_name(t) {
                    Some(x) => tys.push(x),
                    None => ok = false,
                }
            }
            if !ok {
                return None;
            }
            vs.push((v.ident.to_string(), tys));
        }
        let mut out = String::new();
        write_docs(&mut out, &doc_lines(&e.attrs));
        let rendered: Vec<String> = vs.iter().map(|(n, fs)| if fs.is_empty() { n.clone() } else { format!("{}({})", n, fs.join(", ")) }).collect();
        out.push_str(&format!("type {} = {}\n\n", e.ident, rendered.join(" | ")));
        Some(out)
    }

    fn extern_decl(&mut self, f: &syn::ItemFn) -> Option<String> {
        if !f.sig.generics.params.is_empty() || f.sig.generics.where_clause.is_some() {
            self.err(f.sig.ident.span(), format!("`#[tato]` fn `{}` has generic parameters, which are not supported", f.sig.ident));
            return None;
        }
        if f.sig.asyncness.is_some() || f.sig.constness.is_some() || f.sig.unsafety.is_some() || f.sig.abi.is_some() || f.sig.variadic.is_some() {
            self.err(f.sig.ident.span(), format!("`#[tato]` fn `{}` must be a plain synchronous, safe, non-variadic fn", f.sig.ident));
            return None;
        }
        let mut params = vec![];
        let mut ok = true;
        for input in &f.sig.inputs {
            match input {
                FnArg::Receiver(r) => {
                    self.err(r.self_token.span, format!("`#[tato]` fn `{}` takes `self`, which is not supported", f.sig.ident));
                    ok = false;
                }
                FnArg::Typed(pt) => {
                    let name = match pt.pat.as_ref() {
                        Pat::Ident(pi) if pi.by_ref.is_none() && pi.subpat.is_none() => Some(pi.ident.to_string()),
                        other => {
                            self.err(other.span(), format!("`#[tato]` fn `{}` has a parameter pattern that is not a plain name", f.sig.ident));
                            ok = false;
                            None
                        }
                    };
                    let ty = self.type_name(&pt.ty);
                    match (name, ty) {
                        (Some(n), Some(t)) => params.push((n, t)),
                        _ => ok = false,
                    }
                }
            }
        }
        let ret = match &f.sig.output {
            ReturnType::Default => Some("Unit".to_string()),
            ReturnType::Type(_, t) => self.type_name(t),
        };
        let ret = ret?;
        if !ok {
            return None;
        }
        let mut out = String::new();
        let docs = doc_lines(&f.attrs);
        if docs.is_empty() {
            out.push_str("/// Exported from Rust.\n");
        } else {
            write_docs(&mut out, &docs);
        }
        let ps: Vec<String> = params.iter().map(|(n, t)| format!("{}: {}", n, t)).collect();
        out.push_str(&format!("extern fn {}({}) -> {}\n\n", f.sig.ident, ps.join(", "), ret));
        Some(out)
    }
}
