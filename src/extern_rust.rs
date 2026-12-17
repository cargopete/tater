//! `extern rust` blocks: generate a Rust crate that links the tato runtime, compile it with
//! the host toolchain and run the resulting native binary. `tato run` reuses the cached build.
//!
//! Effects declared on an `extern fn` are checked by the tato checker like any other fn's.
//! Rust code is native and cannot be inspected, so the declaration is a promise: the compiler
//! checks types and names, not what the Rust body does.

use crate::ast::*;
use crate::diag::{render_human, Diag, Span};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

pub enum BuildError {
    Diags(Vec<Diag>),
    Message(String),
}

pub fn has_extern(items: &[Item]) -> bool {
    items.iter().any(|it| matches!(it, Item::Extern(_)))
}

fn cache_root() -> PathBuf {
    if let Ok(d) = std::env::var("TATO_CACHE_DIR") {
        return PathBuf::from(d);
    }
    if let Ok(d) = std::env::var("XDG_CACHE_HOME") {
        return PathBuf::from(d).join("tato");
    }
    if let Ok(h) = std::env::var("HOME") {
        return PathBuf::from(h).join(".cache/tato");
    }
    std::env::temp_dir().join("tato-cache")
}

fn fnv(s: &str, h: &mut u64) {
    for b in s.bytes() {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x1000_0000_01b3);
    }
}

/// Names of required Rust tools that are not on PATH, or a message if one is broken.
fn missing_toolchain() -> Result<(), String> {
    let mut missing = vec![];
    for tool in ["cargo", "rustc"] {
        match Command::new(tool).arg("--version").output() {
            Ok(o) if o.status.success() => {}
            Ok(o) => {
                let err = String::from_utf8_lossy(&o.stderr);
                return Err(format!("Rust toolchain `{}` is not usable: {}", tool, err.trim()));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing.push(format!("`{}`", tool)),
            Err(e) => return Err(format!("cannot run `{}`: {}", tool, e)),
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "missing Rust toolchain: {} not found on PATH; install Rust with rustup (https://rustup.rs) or add cargo and rustc to PATH",
            missing.join(" and ")
        ))
    }
}

struct Types {
    records: HashMap<String, Vec<(String, TypeExpr)>>,
    sums: HashMap<String, Vec<(String, Vec<TypeExpr>)>>,
}

impl Types {
    fn new(items: &[Item]) -> Types {
        let mut records = HashMap::new();
        let mut sums = HashMap::new();
        for it in items {
            if let Item::Type(t) = it {
                match &t.body {
                    TypeBody::Record(fs) => {
                        records.insert(t.name.clone(), fs.iter().map(|f| (f.name.clone(), f.ty.clone())).collect());
                    }
                    TypeBody::Sum(vs) => {
                        sums.insert(t.name.clone(), vs.iter().map(|v| (v.name.clone(), v.fields.clone())).collect());
                    }
                }
            }
        }
        Types { records, sums }
    }
}

fn key_of(t: &TypeExpr) -> String {
    match t.name.as_str() {
        "Int" => "int".into(),
        "Bool" => "bool".into(),
        "Text" => "text".into(),
        "Unit" => "unit".into(),
        "List" => format!("list_{}", key_of(&t.args[0])),
        "Option" => format!("opt_{}", key_of(&t.args[0])),
        "Result" => format!("res_{}_{}", key_of(&t.args[0]), key_of(&t.args[1])),
        n => format!("name_{}", n),
    }
}

fn rust_ty(t: &TypeExpr, types: &Types) -> Result<String, String> {
    // A linter for the generated code is not useful; every name here is valid Rust.
    Ok(match t.name.as_str() {
        "Int" => "i64".into(),
        "Bool" => "bool".into(),
        "Text" => "String".into(),
        "Unit" => "()".into(),
        "List" => format!("Vec<{}>", rust_ty(&t.args[0], types)?),
        "Option" => format!("Option<{}>", rust_ty(&t.args[0], types)?),
        "Result" => format!("Result<{}, {}>", rust_ty(&t.args[0], types)?, rust_ty(&t.args[1], types)?),
        n if types.records.contains_key(n) || types.sums.contains_key(n) => n.to_string(),
        n => return Err(format!("type `{}` cannot cross the Rust boundary", n)),
    })
}

fn tato_ty(t: &TypeExpr) -> String {
    t.to_string()
}

/// Collects every type in the signatures, with the names of its conversion helpers.
fn collect_types(t: &TypeExpr, types: &Types, done: &mut BTreeMap<String, (String, String)>) -> Result<(), String> {
    let key = key_of(t);
    if done.contains_key(&key) {
        return Ok(());
    }
    let to = format!("__to_{}", key);
    let from = format!("__from_{}", key);
    done.insert(key, (to, from));
    match t.name.as_str() {
        "Int" | "Bool" | "Text" | "Unit" => {}
        "List" | "Option" => collect_types(&t.args[0], types, done)?,
        "Result" => {
            collect_types(&t.args[0], types, done)?;
            collect_types(&t.args[1], types, done)?;
        }
        n if types.records.contains_key(n) => {
            for (_, ft) in &types.records[n] {
                collect_types(ft, types, done)?;
            }
        }
        n if types.sums.contains_key(n) => {
            for (_, fs) in &types.sums[n] {
                for ft in fs {
                    collect_types(ft, types, done)?;
                }
            }
        }
        n => return Err(format!("type `{}` cannot cross the Rust boundary", n)),
    }
    Ok(())
}

fn type_for_key(key: &str, blocks: &[&ExternBlock]) -> Option<TypeExpr> {
    fn find(t: &TypeExpr, key: &str) -> Option<TypeExpr> {
        if key_of(t) == key {
            return Some(t.clone());
        }
        for a in &t.args {
            if let Some(f) = find(a, key) {
                return Some(f);
            }
        }
        None
    }
    for b in blocks {
        for f in &b.fns {
            for p in &f.params {
                if let Some(t) = find(&p.ty, key) {
                    return Some(t);
                }
            }
            if let Some(t) = find(&f.ret, key) {
                return Some(t);
            }
        }
    }
    None
}

fn gen_helpers_ordered(types: &Types, blocks: &[&ExternBlock]) -> Result<String, String> {
    let mut done = BTreeMap::new();
    for b in blocks {
        for f in &b.fns {
            for p in &f.params {
                collect_types(&p.ty, types, &mut done)?;
            }
            collect_types(&f.ret, types, &mut done)?;
        }
    }
    let mut keys: Vec<String> = done.keys().cloned().collect();
    keys.sort_by(|a, b| (a.len(), a).cmp(&(b.len(), b)));
    let mut out = String::new();
    for key in keys {
        let t = type_for_key(&key, blocks).ok_or_else(|| format!("internal: no type for {}", key))?;
        let rty = rust_ty(&t, types)?;
        let (to, from) = &done[&key];
        let (to_body, from_body) = conversion_bodies(types, &t, &done)?;
        out.push_str(&format!(
            "#[allow(clippy::all)]\nfn {}(v: &Value) -> Result<{}, String> {{ {} }}\nfn {}(v: {}) -> Value {{ {} }}\n",
            to, rty, to_body, from, rty, from_body
        ));
    }
    Ok(out)
}

fn conversion_bodies(types: &Types, t: &TypeExpr, done: &BTreeMap<String, (String, String)>) -> Result<(String, String), String> {
    Ok(match t.name.as_str() {
        "Int" => ("match v { Value::Int(x) => Ok(*x), _ => Err(format!(\"expected Int, found {}\", v.debug())) }".into(), "Value::Int(v)".into()),
        "Bool" => ("match v { Value::Bool(x) => Ok(*x), _ => Err(format!(\"expected Bool, found {}\", v.debug())) }".into(), "Value::Bool(v)".into()),
        "Text" => ("match v { Value::Text(x) => Ok(x.clone()), _ => Err(format!(\"expected Text, found {}\", v.debug())) }".into(), "Value::Text(v)".into()),
        "Unit" => ("match v { Value::Unit => Ok(()), _ => Err(format!(\"expected Unit, found {}\", v.debug())) }".into(), "Value::Unit".into()),
        "List" => {
            let inner = &t.args[0];
            let (it, ifrom) = &done[&key_of(inner)];
            (
                format!(
                    "match v {{ Value::List(xs) => xs.iter().map(|x| {}(x)).collect(), _ => Err(format!(\"expected {}, found {{}}\", v.debug())) }}",
                    it,
                    tato_ty(t)
                ),
                format!("Value::List(v.into_iter().map({}).collect())", ifrom),
            )
        }
        "Option" => {
            let inner = &t.args[0];
            let (it, ifrom) = &done[&key_of(inner)];
            (
                format!(
                    "match v {{ Value::Variant(n, xs) if n == \"Some\" && xs.len() == 1 => Ok(Some({}(&xs[0])?)), Value::Variant(n, xs) if n == \"None\" && xs.is_empty() => Ok(None), _ => Err(format!(\"expected {}, found {{}}\", v.debug())) }}",
                    it,
                    tato_ty(t)
                ),
                format!("match v {{ Some(x) => Value::Variant(\"Some\".into(), vec![{}(x)]), None => Value::Variant(\"None\".into(), vec![]) }}", ifrom),
            )
        }
        "Result" => {
            let (a, b) = (&t.args[0], &t.args[1]);
            let (at, afrom) = &done[&key_of(a)];
            let (bt, bfrom) = &done[&key_of(b)];
            (
                format!(
                    "match v {{ Value::Variant(n, xs) if n == \"Ok\" && xs.len() == 1 => Ok(Ok({}(&xs[0])?)), Value::Variant(n, xs) if n == \"Err\" && xs.len() == 1 => Ok(Err({}(&xs[0])?)), _ => Err(format!(\"expected {}, found {{}}\", v.debug())) }}",
                    at,
                    bt,
                    tato_ty(t)
                ),
                format!(
                    "match v {{ Ok(x) => Value::Variant(\"Ok\".into(), vec![{}(x)]), Err(e) => Value::Variant(\"Err\".into(), vec![{}(e)]) }}",
                    afrom, bfrom
                ),
            )
        }
        n if types.records.contains_key(n) => {
            let fields = &types.records[n];
            let mut ctor = vec![];
            for (fname, ft) in fields {
                let (fto, _) = &done[&key_of(ft)];
                ctor.push(format!("{}: {}(__get(\"{}\")?)?", fname, fto, fname));
            }
            let mut sorted: Vec<&(String, TypeExpr)> = fields.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            let mut enc = vec![];
            for (fname, ft) in sorted {
                let (_, ffrom) = &done[&key_of(ft)];
                enc.push(format!("(\"{}\".into(), {}(v.{}))", fname, ffrom, fname));
            }
            (
                format!(
                    "match v {{ Value::Record(n, fs) if n == \"{n}\" => {{ let __get = |k: &str| fs.iter().find(|(f, _)| f == k).map(|(_, x)| x).ok_or_else(|| format!(\"record {n} is missing field `{{}}`\", k)); Ok({n} {{ {} }}) }} _ => Err(format!(\"expected {n}, found {{}}\", v.debug())) }}",
                    ctor.join(", ")
                ),
                format!("Value::Record(\"{}\".into(), vec![{}])", n, enc.join(", ")),
            )
        }
        n if types.sums.contains_key(n) => {
            let vs = &types.sums[n];
            let mut to_arms = vec![];
            let mut from_arms = vec![];
            for (vname, fields) in vs {
                if fields.is_empty() {
                    to_arms.push(format!("Value::Variant(n, xs) if n == \"{}\" && xs.is_empty() => Ok({}::{}),", vname, n, vname));
                    from_arms.push(format!("{}::{} => Value::Variant(\"{}\".into(), vec![]),", n, vname, vname));
                } else {
                    let mut vals = vec![];
                    let mut pats = vec![];
                    let mut encs = vec![];
                    for (i, ft) in fields.iter().enumerate() {
                        let (fto, ffrom) = &done[&key_of(ft)];
                        vals.push(format!("{}(&xs[{}])?", fto, i));
                        pats.push(format!("f{}", i));
                        encs.push(format!("{}(f{})", ffrom, i));
                    }
                    to_arms.push(format!(
                        "Value::Variant(n, xs) if n == \"{}\" && xs.len() == {} => Ok({}::{}({})),",
                        vname,
                        fields.len(),
                        n,
                        vname,
                        vals.join(", ")
                    ));
                    from_arms.push(format!("{}::{}({}) => Value::Variant(\"{}\".into(), vec![{}]),", n, vname, pats.join(", "), vname, encs.join(", ")));
                }
            }
            (
                format!("match v {{ {} _ => Err(format!(\"expected {}, found {{}}\", v.debug())) }}", to_arms.join(" "), tato_ty(t)),
                format!("match v {{ {} }}", from_arms.join(" ")),
            )
        }
        n => return Err(format!("type `{}` cannot cross the Rust boundary", n)),
    })
}

struct Src {
    text: String,
    lines: usize,
}

impl Src {
    fn line(&mut self, s: &str) {
        self.text.push_str(s);
        self.text.push('\n');
        self.lines += s.matches('\n').count() + 1;
    }
    fn next_line(&self) -> usize {
        self.lines + 1
    }
}

struct CheckLine {
    span: Span,
    name: String,
    expected: String,
}

struct Prepared {
    binary: PathBuf,
}

fn prepare(file: &Path, src: &str, items: &[Item]) -> Result<Prepared, BuildError> {
    let types = Types::new(items);
    let blocks: Vec<&ExternBlock> = items
        .iter()
        .filter_map(|it| match it {
            Item::Extern(e) => Some(e),
            _ => None,
        })
        .collect();
    let dir = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut impls: Vec<(String, String)> = vec![];
    for b in &blocks {
        let p = dir.join(&b.source);
        match std::fs::read_to_string(&p) {
            Ok(s) => impls.push((b.source.clone(), s)),
            Err(e) => {
                let d = Diag::new("E0406", b.source_span, format!("cannot read Rust source `{}`: {}", p.display(), e));
                return Err(BuildError::Diags(vec![d]));
            }
        }
    }
    let mut key = 0xcbf2_9ce4_8422_2325u64;
    fnv(src, &mut key);
    fnv(file.file_name().and_then(|s| s.to_str()).unwrap_or("main.tato"), &mut key);
    fnv(env!("CARGO_MANIFEST_DIR"), &mut key);
    for (name, body) in &impls {
        fnv(name, &mut key);
        fnv(body, &mut key);
    }
    for b in &blocks {
        for (n, v, _) in &b.crates {
            fnv(n, &mut key);
            fnv(v, &mut key);
        }
    }
    let hash = format!("{:016x}", key);
    let cache = cache_root();
    let crate_name = format!("tato_extern_{}", hash);
    let crate_dir = cache.join(format!("crate-{}", hash));
    let target_dir = cache.join("target");
    let binary = target_dir.join("debug").join(&crate_name);
    if binary.exists() {
        return Ok(Prepared { binary });
    }
    std::fs::create_dir_all(crate_dir.join("src")).map_err(|e| BuildError::Message(format!("cannot create cache dir: {}", e)))?;
    std::fs::create_dir_all(&target_dir).map_err(|e| BuildError::Message(format!("cannot create cache dir: {}", e)))?;
    for (i, (_, body)) in impls.iter().enumerate() {
        std::fs::write(crate_dir.join("src").join(format!("impl_{}.rs", i)), body)
            .map_err(|e| BuildError::Message(format!("cannot write generated crate: {}", e)))?;
    }
    let tato_path = env!("CARGO_MANIFEST_DIR").replace('\\', "\\\\").replace('"', "\\\"");
    let mut manifest = format!(
        "[package]\nname = \"{}\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[dependencies]\ntato = {{ path = \"{}\", default-features = false }}\n",
        crate_name, tato_path
    );
    for b in &blocks {
        for (n, v, _) in &b.crates {
            manifest.push_str(&format!("{} = {:?}\n", serde_json::to_string(n).unwrap(), v));
        }
    }
    manifest.push_str("\n[workspace]\n");
    std::fs::write(crate_dir.join("Cargo.toml"), manifest).map_err(|e| BuildError::Message(format!("cannot write generated crate: {}", e)))?;

    let mut s = Src { text: String::new(), lines: 0 };
    s.line("#![allow(dead_code, unused_imports, unused_variables, unused_mut, non_snake_case, clippy::all)]");
    s.line("use tato::diag::{render_human, Diag, Span};");
    s.line("use tato::interp::{Interp, Native, Value};");
    // User types are available to the Rust implementation under their tato names.
    for it in items {
        if let Item::Type(t) = it {
            match &t.body {
                TypeBody::Record(fs) => {
                    let fields: Vec<String> = fs
                        .iter()
                        .map(|f| Ok(format!("pub {}: {}", f.name, rust_ty(&f.ty, &types)?)))
                        .collect::<Result<_, String>>()
                        .map_err(BuildError::Message)?;
                    s.line("#[derive(Clone, Debug)]");
                    s.line(&format!("pub struct {} {{ {} }}", t.name, fields.join(", ")));
                }
                TypeBody::Sum(vs) => {
                    let mut defs = vec![];
                    for v in vs {
                        if v.fields.is_empty() {
                            defs.push(v.name.clone());
                        } else {
                            let fs: Vec<String> = v.fields.iter().map(|f| rust_ty(f, &types)).collect::<Result<_, String>>().map_err(BuildError::Message)?;
                            defs.push(format!("{}({})", v.name, fs.join(", ")));
                        }
                    }
                    s.line("#[derive(Clone, Debug)]");
                    s.line(&format!("pub enum {} {{ {} }}", t.name, defs.join(", ")));
                }
            }
        }
    }
    for (i, _) in impls.iter().enumerate() {
        s.line(&format!("include!(\"impl_{}.rs\");", i));
    }
    let helpers = gen_helpers_ordered(&types, &blocks).map_err(BuildError::Message)?;
    for l in helpers.lines() {
        s.line(l);
    }
    let tato_file = file.file_name().and_then(|s| s.to_str()).unwrap_or("main.tato").to_string();
    s.line(&format!("const TATO_SRC: &str = {:?};", src));
    s.line(&format!("const TATO_FILE: &str = {:?};", tato_file));

    let mut checks: BTreeMap<usize, CheckLine> = BTreeMap::new();
    for b in &blocks {
        for (i, f) in b.fns.iter().enumerate() {
            let mut rps = vec![];
            for p in &f.params {
                rps.push(rust_ty(&p.ty, &types).map_err(BuildError::Message)?);
            }
            let rret = rust_ty(&f.ret, &types).map_err(BuildError::Message)?;
            let rsig = format!("fn({}) -> {}", rps.join(", "), rret);
            s.line("#[allow(unused)]");
            s.line(&format!("fn __tato_sig_{}() {{", i));
            let ln = s.next_line();
            s.line(&format!("    let _: {} = {};", rsig, f.name));
            s.line("}");
            let tps: Vec<String> = f.params.iter().map(|p| format!("{}: {}", p.name, p.ty)).collect();
            let tato_sig = format!("fn {}({}) -> {}", f.name, tps.join(", "), f.ret);
            checks.insert(ln, CheckLine { span: f.body.span, name: f.name.clone(), expected: format!("{} (Rust `{}`)", tato_sig, rsig) });
        }
    }

    for (bi, b) in blocks.iter().enumerate() {
        for (fi, f) in b.fns.iter().enumerate() {
            let call_name = format!("__tato_call_{}_{}", bi, fi);
            let rret = rust_ty(&f.ret, &types).map_err(BuildError::Message)?;
            s.line(&format!("fn {}(args: &[Value]) -> Result<Value, String> {{", call_name));
            if f.params.is_empty() {
                s.line("    let _ = args;");
            } else {
                s.line(&format!(
                    "    if args.len() != {} {{ return Err(format!(\"`{}` takes {} argument(s), got {{}}\", args.len())); }}",
                    f.params.len(),
                    f.name,
                    f.params.len()
                ));
            }
            let mut arg_names = vec![];
            for (pi, p) in f.params.iter().enumerate() {
                let rty = rust_ty(&p.ty, &types).map_err(BuildError::Message)?;
                let to = format!("__to_{}", key_of(&p.ty));
                let name = format!("__arg{}", pi);
                s.line(&format!("    let {}: {} = {}(&args[{}]).map_err(|e| format!(\"argument {} of `{}`: {{}}\", e))?;", name, rty, to, pi, pi + 1, f.name));
                arg_names.push(name);
            }
            let from = format!("__from_{}", key_of(&f.ret));
            s.line(&format!("    let __r: {} = {}({});", rret, f.name, arg_names.join(", ")));
            s.line(&format!("    Ok({}(__r))", from));
            s.line("}");
        }
    }

    s.line("struct Externs;");
    s.line("impl Native for Externs {");
    s.line("    fn call(&self, name: &str, args: &[Value], _depth: usize, call_span: Span) -> Option<Result<Value, Diag>> {");
    s.line("        let r = match name {");
    for (bi, b) in blocks.iter().enumerate() {
        for (fi, f) in b.fns.iter().enumerate() {
            s.line(&format!("            {:?} => __tato_call_{}_{}(args),", f.name, bi, fi));
        }
    }
    s.line("            _ => return None,");
    s.line("        };");
    s.line("        Some(r.map_err(|m| Diag::new(\"E0406\", call_span, m)))");
    s.line("    }");
    s.line("}");
    s.line("fn main() {");
    s.line("    let (items, diags) = tato::check_source(TATO_SRC);");
    s.line("    if !diags.is_empty() {");
    s.line("        for d in &diags { eprintln!(\"{}\", render_human(d, TATO_FILE, TATO_SRC)); }");
    s.line("        std::process::exit(1);");
    s.line("    }");
    s.line("    let items = items.unwrap();");
    s.line("    let ext = Externs;");
    s.line("    let mut it = Interp::new(TATO_SRC, &items);");
    s.line("    it.echo = true;");
    s.line("    it.native = Some(&ext);");
    s.line("    match it.run_main() {");
    s.line("        Ok(v) => { if v != Value::Unit { println!(\"=> {}\", v.debug()); } }");
    s.line("        Err(d) => { eprintln!(\"{}\", render_human(&d, TATO_FILE, TATO_SRC)); std::process::exit(1); }");
    s.line("    }");
    s.line("}");
    std::fs::write(crate_dir.join("src/main.rs"), &s.text).map_err(|e| BuildError::Message(format!("cannot write generated crate: {}", e)))?;

    missing_toolchain().map_err(BuildError::Message)?;
    let out = Command::new("cargo")
        .args(["build", "--message-format=json", "--manifest-path"])
        .arg(crate_dir.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(&target_dir)
        .output()
        .map_err(|e| BuildError::Message(format!("cannot run cargo: {}", e)))?;
    if !out.status.success() {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut mapped: Vec<Diag> = vec![];
        let mut seen = std::collections::BTreeSet::new();
        let mut rendered = vec![];
        for line in stdout.lines() {
            let Ok(j) = serde_json::from_str::<serde_json::Value>(line) else { continue };
            if j["reason"] != "compiler-message" {
                continue;
            }
            let msg = &j["message"];
            if msg["level"] != "error" {
                continue;
            }
            let mut hit: Option<&CheckLine> = None;
            for sp in msg["spans"].as_array().into_iter().flatten() {
                let fname = sp["file_name"].as_str().unwrap_or("");
                if fname.ends_with("main.rs") {
                    if let Some(line) = sp["line_start"].as_u64() {
                        if let Some(c) = checks.get(&(line as usize)) {
                            hit = Some(c);
                            break;
                        }
                    }
                }
            }
            if let Some(c) = hit {
                if seen.insert(c.name.clone()) {
                    let rustc = msg["message"].as_str().unwrap_or("signature mismatch");
                    mapped.push(Diag::new(
                        "E0201",
                        c.span,
                        format!("Rust function `{}` does not match its tato declaration: expected {}; rustc: {}", c.name, c.expected, rustc),
                    ));
                }
            } else if !msg["rendered"].as_str().unwrap_or("").is_empty() {
                rendered.push(msg["rendered"].as_str().unwrap_or("").to_string());
            }
        }
        if !mapped.is_empty() {
            return Err(BuildError::Diags(mapped));
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = if !rendered.is_empty() {
            rendered.join("\n")
        } else if !stderr.trim().is_empty() {
            stderr.to_string()
        } else {
            stdout.to_string()
        };
        return Err(BuildError::Message(format!("Rust build failed:\n{}", detail.trim_end())));
    }
    if !binary.exists() {
        return Err(BuildError::Message(format!("cargo reported success but `{}` was not produced", binary.display())));
    }
    Ok(Prepared { binary })
}

/// Build a native binary at `out`. Also used by `tato run` via `build_cached`.
pub fn build_to(file: &Path, src: &str, items: &[Item], out: &Path) -> Result<PathBuf, BuildError> {
    let p = prepare(file, src, items)?;
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| BuildError::Message(format!("cannot create {}: {}", parent.display(), e)))?;
    }
    std::fs::copy(&p.binary, out).map_err(|e| BuildError::Message(format!("cannot write {}: {}", out.display(), e)))?;
    Ok(out.to_path_buf())
}

/// The cached native binary for `tato run`.
pub fn build_cached(file: &Path, src: &str, items: &[Item]) -> Result<PathBuf, BuildError> {
    Ok(prepare(file, src, items)?.binary)
}

/// Print a build error the same way diagnostics are printed, and return an exit code.
pub fn report(file: &Path, src: &str, err: BuildError) -> u8 {
    let name = file.file_name().and_then(|s| s.to_str()).unwrap_or("main.tato");
    match err {
        BuildError::Diags(ds) => {
            for d in &ds {
                eprintln!("{}", render_human(d, name, src));
            }
            eprintln!("{} error(s) in {}", ds.len(), name);
            1
        }
        BuildError::Message(m) => {
            eprintln!("error: {}", m);
            1
        }
    }
}
