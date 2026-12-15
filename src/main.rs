use std::process::ExitCode;
use tato::diag::{render_human, render_json, to_json, LineMap};

const USAGE: &str = "tato v0.1: an agent-first language

usage:
  tato check <file> [--json]     parse, type-check, effect-check, verify machines and rules
  tato run <file> [--jit]        check, then run `main` with contracts enabled
  tato test <file> [--json] [--jit]
                                 check, then run every `test` block
  tato jit <file>                which functions `--jit` compiles to native code, and why the rest stay interpreted
  tato view <file> [--mermaid]   human view: signatures, effects, contracts, rules, machines
  tato explain <code>            long-form explanation of a diagnostic code
  tato fix <file> [--dry-run]    apply all `safe` fixes in place (or print a diff)

exit codes: 0 ok, 1 diagnostics or failed tests, 2 usage";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flags: Vec<&str> = args.iter().filter(|a| a.starts_with("--")).map(|s| s.as_str()).collect();
    let pos: Vec<&str> = args.iter().filter(|a| !a.starts_with("--")).map(|s| s.as_str()).collect();
    let has = |f: &str| flags.contains(&f);
    let (Some(cmd), Some(arg)) = (pos.first(), pos.get(1)) else {
        eprintln!("{}", USAGE);
        return ExitCode::from(2);
    };
    if *cmd == "explain" {
        return match tato::explain::render(arg) {
            Some(t) => {
                print!("{}", t);
                ExitCode::SUCCESS
            }
            None => {
                eprintln!("unknown code `{}`; codes are E01xx syntax, E02xx types, E03xx effects, E04xx contracts, E05xx machines, E06xx rules", arg);
                ExitCode::from(1)
            }
        };
    }
    let path = std::path::Path::new(arg);
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot read {}: {}", arg, e);
            return ExitCode::from(2);
        }
    };
    let file = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| arg.to_string());
    let json = has("--json");
    let (items, diags) = tato::check_source(&src);

    let report = |diags: &[tato::diag::Diag]| {
        if json {
            print!("{}", render_json(diags, &file, &src));
        } else {
            for d in diags {
                eprintln!("{}", render_human(d, &file, &src));
            }
            eprintln!("{} error(s) in {}", diags.len(), file);
        }
    };

    match *cmd {
        "check" => {
            if json {
                print!("{}", render_json(&diags, &file, &src));
            } else if diags.is_empty() {
                println!("ok: {} checks clean ({} items)", file, items.as_ref().map(|i| i.len()).unwrap_or(0));
            } else {
                report(&diags);
            }
            if diags.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        "fix" => {
            let (fixed, n) = tato::fix_source(&src);
            if has("--dry-run") {
                if n > 0 {
                    print!("{}", tato::line_diff(&file, &src, &fixed));
                }
                println!("{} safe edit(s) would be applied", n);
            } else {
                if n > 0 {
                    if let Err(e) = std::fs::write(path, &fixed) {
                        eprintln!("cannot write {}: {}", arg, e);
                        return ExitCode::from(2);
                    }
                }
                println!("applied {} safe edit(s) to {}", n, file);
            }
            let (_, left) = tato::check_source(&fixed);
            if left.is_empty() {
                ExitCode::SUCCESS
            } else {
                eprintln!("{} diagnostic(s) remain; they need a `suggested` fix or a manual change (run `tato check`)", left.len());
                ExitCode::from(1)
            }
        }
        "view" | "run" | "test" | "jit" if !diags.is_empty() => {
            report(&diags);
            ExitCode::from(1)
        }
        "view" => {
            print!("{}", tato::view::render(&src, items.as_ref().unwrap(), has("--mermaid")));
            ExitCode::SUCCESS
        }
        "jit" => jit_report(&file, &src, &items.unwrap()),
        "run" => {
            let items = items.unwrap();
            let native = if has("--jit") { compile(&src, &items) } else { None };
            let mut it = tato::interp::Interp::new(&src, &items);
            it.echo = true;
            it.native = native.as_deref();
            match it.run_main() {
                Ok(v) => {
                    if v != tato::interp::Value::Unit {
                        println!("=> {}", v.debug());
                    }
                    ExitCode::SUCCESS
                }
                Err(d) => {
                    eprintln!("{}", render_human(&d, &file, &src));
                    ExitCode::from(1)
                }
            }
        }
        "test" => {
            let items = items.unwrap();
            let native = if has("--jit") { compile(&src, &items) } else { None };
            let results = tato::run_tests_with(&src, &items, native.as_deref());
            let lm = LineMap::new(&src);
            let failed = results.iter().filter(|r| r.result.is_err()).count();
            let passed = results.len() - failed;
            for r in &results {
                if json {
                    let mut o = serde_json::json!({"test": r.name, "status": if r.result.is_ok() {"pass"} else {"fail"}});
                    if let Err(d) = &r.result {
                        o["diagnostic"] = serde_json::to_value(to_json(d, &file, &lm)).unwrap();
                    }
                    println!("{}", o);
                } else {
                    match &r.result {
                        Ok(()) => println!("test \"{}\" ... ok", r.name),
                        Err(d) => {
                            println!("test \"{}\" ... FAILED", r.name);
                            println!("{}", render_human(d, &file, &src));
                        }
                    }
                }
            }
            if json {
                println!("{{\"summary\":{{\"passed\":{},\"failed\":{},\"ok\":{}}}}}", passed, failed, failed == 0);
            } else {
                println!("test result: {}. {} passed; {} failed", if failed == 0 { "ok" } else { "FAILED" }, passed, failed);
            }
            if failed == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        _ => {
            eprintln!("unknown command `{}`\n\n{}", cmd, USAGE);
            ExitCode::from(2)
        }
    }
}

/// Without native code the program still runs, on the interpreter, so this only warns.
#[cfg(feature = "jit")]
fn compile(src: &str, items: &[tato::ast::Item]) -> Option<Box<dyn tato::interp::Native>> {
    match tato::jit::Jit::compile(src, items) {
        Ok(j) => Some(Box::new(j)),
        Err(e) => {
            eprintln!("warning: --jit is unavailable, using the interpreter: {}", e);
            None
        }
    }
}

#[cfg(not(feature = "jit"))]
const NO_JIT: &str = "this tato was built without it (`cargo build --release --features jit`)";

#[cfg(not(feature = "jit"))]
fn compile(_: &str, _: &[tato::ast::Item]) -> Option<Box<dyn tato::interp::Native>> {
    eprintln!("warning: --jit is unavailable, using the interpreter: {}", NO_JIT);
    None
}

#[cfg(feature = "jit")]
fn jit_report(file: &str, src: &str, items: &[tato::ast::Item]) -> ExitCode {
    let j = match tato::jit::Jit::compile(src, items) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("cannot compile {}: {}", file, e);
            return ExitCode::from(1);
        }
    };
    let lm = LineMap::new(src);
    let report = j.report();
    for f in &report {
        match &f.native {
            Ok(size) => println!("native  {} ({} bytes)", f.name, size),
            Err((span, why)) => {
                let (line, col) = lm.line_col(span.start);
                println!("interp  {}: {} ({}:{}:{})", f.name, why, file, line, col);
            }
        }
    }
    println!("{} of {} functions compile to native code", report.iter().filter(|f| f.native.is_ok()).count(), report.len());
    ExitCode::SUCCESS
}

#[cfg(not(feature = "jit"))]
fn jit_report(_: &str, _: &str, _: &[tato::ast::Item]) -> ExitCode {
    eprintln!("no JIT: {}", NO_JIT);
    ExitCode::from(2)
}
