//! Generate a host executable with rustc. Bundle the exact runtime this CLI was built with.
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use tato::ast::{BinOp, Expr, ExprKind, FnDecl, Item, UnOp};

macro_rules! runtime {
    ($($name:ident => $path:literal),*) => {
        concat!("extern crate self as tato;\n", $("mod ", stringify!($name), " {\n", include_str!($path), "\n}\n",)*)
    };
}

const RUNTIME: &str = runtime!(
    ast => "ast.rs", diag => "diag/core.rs", explain => "explain.rs", interp => "interp.rs",
    lexer => "lexer.rs", parser => "parser.rs", repair => "repair.rs", run => "run.rs"
);

// Only emit pure expressions. Checked arithmetic returns None on a trap, so the interpreter
// can replay the call and report the exact source span without repeating any effects.
fn expression(e: &Expr, f: &FnDecl) -> Option<String> {
    let emit = |e| expression(e, f);
    Some(match &e.kind {
        ExprKind::Int(n) => format!("{n}i64"),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Var(name) => format!("(*p{})", f.params.iter().position(|p| p.name == *name)?),
        ExprKind::Block(stmts, tail) if stmts.is_empty() => emit(tail)?,
        ExprKind::Unary(UnOp::Neg, x) => format!("({}).checked_neg()?", emit(x)?),
        ExprKind::Unary(UnOp::Not, x) => format!("(!{})", emit(x)?),
        ExprKind::If(c, a, b) => format!("(if {} {{ {} }} else {{ {} }})", emit(c)?, emit(a)?, emit(b)?),
        ExprKind::Binary(op, a, b) => {
            let (a, b) = (emit(a)?, emit(b)?);
            let method = match op {
                BinOp::Add => "checked_add",
                BinOp::Sub => "checked_sub",
                BinOp::Mul => "checked_mul",
                BinOp::Div => "checked_div",
                _ => return Some(format!("({a} {} {b})", op.as_str())),
            };
            format!("({a}).{method}({b})?")
        }
        _ => return None,
    })
}

fn arm(f: &FnDecl) -> Result<String, &'static str> {
    if !f.requires.is_empty() || !f.ensures.is_empty() {
        return Err("contract");
    }
    let scalar = |ty: &str| match ty {
        "Int" => Ok("Int"),
        "Bool" => Ok("Bool"),
        _ => Err("non-scalar signature"),
    };
    let ret = scalar(&f.ret.name)?;
    let mut params = String::new();
    for (i, p) in f.params.iter().enumerate() {
        params.push_str(&format!("Value::{}(p{i}),", scalar(&p.ty.name)?));
    }
    let body = expression(&f.body, f).ok_or("outside scalar expression subset")?;
    Ok(format!("({:?}, [{params}]) => Some(Ok(Value::{ret}({body}))),\n", f.name))
}

pub fn compile(path: &Path, file: &str, src: &str, items: &[Item], output: &str) -> io::Result<()> {
    let output = Path::new(output);
    if output.canonicalize().ok() == Some(path.canonicalize()?) {
        return Err(io::Error::other("output would overwrite the source"));
    }
    let mut arms = String::new();
    let mut report = Vec::new();
    let mut count = 0;
    for item in items {
        if let Item::Fn(f) = item {
            match arm(f) {
                Ok(code) => {
                    arms.push_str(&code);
                    count += 1;
                    report.push(format!("native  {}", f.name));
                }
                Err(reason) => report.push(format!("interp  {}: {reason}", f.name)),
            }
        }
    }
    let program = format!(
        r#"
use interp::Value;
struct Compiled;
impl interp::Native for Compiled {{
    fn call(&self, name: &str, args: &[Value], depth: usize, _: diag::Span) -> Option<Result<Value, diag::Diag>> {{
        if depth > interp::MAX_DEPTH {{ return None; }}
        match (name, args) {{
            {arms}
            _ => None,
        }}
    }}
}}
fn main() -> std::process::ExitCode {{
    let src = {src:?};
    let items = parser::parse(src).expect("checked program");
    run::run({file:?}, src, &items, Some(&Compiled))
}}
"#
    );
    // Link beside the destination so a failed compile leaves the previous binary intact.
    let dir = output.with_file_name(format!(".tato-build-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let bin = dir.join(format!("program{}", std::env::consts::EXE_SUFFIX));
    let result = (|| {
        let mut child = Command::new("rustc")
            .args(["--edition=2021", "--crate-name", "tato_program", "-Awarnings", "-Cstrip=symbols", "-", "-o"])
            .arg(&bin)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(|e| io::Error::other(format!("starting rustc: {e}")))?;
        let written = write!(child.stdin.take().unwrap(), "{RUNTIME}{program}");
        let status = child.wait()?;
        written?;
        if !status.success() {
            return Err(io::Error::other(format!("rustc exited with {status}")));
        }
        fs::rename(&bin, output)
    })();
    let _ = fs::remove_file(bin);
    let _ = fs::remove_dir(dir);
    result?;
    for line in &report {
        println!("{line}");
    }
    println!("{count} of {} functions compile to native code", report.len());
    Ok(())
}
