mod scaffold;

use std::process::ExitCode;
use tato::diag::{render_human, render_json, to_json, Applicability, LineMap};

const USAGE: &str = "tato v0.1: an agent-first language

usage:
  tato --version                 print the version
  tato new <name>                start a project: a small tot that runs, with tests
  tato check <file> [--json]     parse, type-check, effect-check, verify machines and rules
  tato run <file> [--jit]        check, then run `main` with contracts enabled
  tato test <file> [--json] [--jit]
                                 check, then run every `test` block
      [--faults]                 then run each test again once per effect call, failing that call with `Err`
      [--fault=N] [--test=NAME]  repeat one fault run: call number N, of the test named NAME (all tests if absent)
  tato jit <file>                which functions `--jit` compiles to native code, and why the rest stay interpreted
  tato view <file> [--mermaid]   human view: signatures, effects, contracts, rules, machines
  tato explain <code>            long-form explanation of a diagnostic code
  tato fix <file>                apply every `safe` fix in place, until none is left
      [--suggested]              also the best `suggested` fix of each diagnostic: guesses and `todo()` holes, so review them
      [--dry-run] [--json]       print a diff instead of writing; report as NDJSON
  tato grammar <format>          the grammar as ebnf, gbnf, lark or structural-tag, for constrained decoding
  tato schema <file>             JSON Schema descriptors (MCP `tools/list` shape) for every `tool`
  tato call <file> <tool> [json] decode a JSON object of arguments, run the tool, print its JSON result
  tato mcp serve <file>          serve the file's tools to an MCP client over stdin and stdout

exit codes: 0 ok, 1 diagnostics or failed tests, 2 usage";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--version" | "-V")) {
        println!("tato {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let flags: Vec<&str> = args.iter().filter(|a| a.starts_with("--")).map(|s| s.as_str()).collect();
    let pos: Vec<&str> = args.iter().filter(|a| !a.starts_with("--")).map(|s| s.as_str()).collect();
    let has = |f: &str| flags.contains(&f);
    let (Some(cmd), Some(arg)) = (pos.first(), pos.get(1)) else {
        eprintln!("{}", USAGE);
        return ExitCode::from(2);
    };
    if *cmd == "new" {
        if pos.len() > 2 {
            eprintln!("`tato new` takes one name\n\n{}", USAGE);
            return ExitCode::from(2);
        }
        return match scaffold::create(std::path::Path::new(arg)) {
            Ok(()) => {
                let dir = arg.trim_end_matches('/');
                println!(
                    "created {}\n\n  cd {}\n  tato run main.tato\n  tato test main.tato\n\nThen try the two things README.md asks you to break.",
                    dir, dir
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{}", e);
                ExitCode::from(2)
            }
        };
    }
    if *cmd == "explain" {
        return match tato::explain::render(arg) {
            Some(t) => {
                print!("{}", t);
                ExitCode::SUCCESS
            }
            None => {
                eprintln!(
                    "unknown code `{}`; codes are E01xx syntax, E02xx types, E03xx effects, E04xx contracts, E05xx machines, E06xx rules, E07xx tools",
                    arg
                );
                ExitCode::from(1)
            }
        };
    }
    if *cmd == "grammar" {
        return match tato::grammar::export(arg) {
            Some(g) => {
                print!("{}", g);
                ExitCode::SUCCESS
            }
            None => {
                eprintln!("unknown grammar format `{}`; formats are {}", arg, tato::grammar::FORMATS.join(", "));
                ExitCode::from(2)
            }
        };
    }
    let mcp = *cmd == "mcp";
    let arg = match (mcp, pos.as_slice()) {
        (false, _) => arg,
        (true, [_, "serve", file]) => file,
        (true, _) => {
            eprintln!("usage: tato mcp serve <file>\n\n{}", USAGE);
            return ExitCode::from(2);
        }
    };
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
            let level = if has("--suggested") { Applicability::Suggested } else { Applicability::Safe };
            let (fixed, log) = tato::fix::fix(&src, level);
            let dry = has("--dry-run");
            if !dry && !log.is_empty() {
                if let Err(e) = std::fs::write(path, &fixed) {
                    eprintln!("cannot write {}: {}", arg, e);
                    return ExitCode::from(2);
                }
            }
            let left = tato::check_source(&fixed).1;
            let exit = if left.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(1) };
            if json {
                for a in &log {
                    let at = serde_json::json!({"line": a.line, "col": a.col});
                    let applied = serde_json::json!({"code": a.code, "title": a.title, "applicability": a.applicability.as_str(), "at": at});
                    println!("{}", serde_json::json!({ "applied": applied }));
                }
                print!("{}", render_json(&left, &file, &fixed));
                return exit;
            }
            if dry && !log.is_empty() {
                print!("{}", tato::line_diff(&file, &src, &fixed));
            }
            for a in &log {
                println!("{}:{}:{} {} ({}): {}", file, a.line, a.col, a.code, a.applicability.as_str(), a.title);
            }
            let n: usize = log.iter().map(|a| a.edits).sum();
            let kind = if level == Applicability::Safe { "safe edit(s)" } else { "safe or suggested edit(s)" };
            if dry {
                println!("{} {} would be applied", n, kind);
            } else {
                println!("applied {} {} to {}", n, kind, file);
            }
            if !left.is_empty() {
                let next = if level == Applicability::Safe { "try `--suggested`, or change them by hand" } else { "change them by hand" };
                eprintln!("{} diagnostic(s) remain; {} (run `tato check`)", left.len(), next);
            }
            exit
        }
        "view" | "run" | "test" | "jit" | "schema" | "call" | "mcp" if !diags.is_empty() => {
            // An MCP client reads stdout as protocol, `--json` or not.
            if mcp {
                for d in &diags {
                    eprintln!("{}", render_human(d, &file, &src));
                }
            } else {
                report(&diags);
            }
            ExitCode::from(1)
        }
        "mcp" => match tato::mcp::serve(&file, &src, &items.unwrap(), std::io::stdin().lock(), std::io::stdout().lock(), std::io::stderr()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("mcp: {}", e);
                ExitCode::from(1)
            }
        },
        "view" => {
            print!("{}", tato::view::render(&src, items.as_ref().unwrap(), has("--mermaid")));
            ExitCode::SUCCESS
        }
        "jit" => jit_report(&file, &src, &items.unwrap()),
        "schema" => {
            println!("{}", serde_json::to_string_pretty(&tato::tool_schemas(items.as_ref().unwrap())).unwrap());
            ExitCode::SUCCESS
        }
        "call" => {
            let items = items.unwrap();
            let names: Vec<&str> = tato::tools(&items).map(|f| f.name.as_str()).collect();
            let Some(tool) = pos.get(2).and_then(|n| tato::tools(&items).find(|f| f.name == *n)) else {
                eprintln!("usage: tato call <file> <tool> [json]; tools in {}: {}", file, if names.is_empty() { "none".to_string() } else { names.join(", ") });
                return ExitCode::from(2);
            };
            let call = tato::call_tool(&src, &items, tool, pos.get(3).copied().unwrap_or("{}"));
            for line in &call.output {
                eprintln!("{}", line);
            }
            match call.result {
                Ok(tato::ToolResult::Ok(v)) => {
                    println!("{}", v);
                    ExitCode::SUCCESS
                }
                Ok(tato::ToolResult::Err(e)) => {
                    println!("{}", e);
                    eprintln!("tool `{}` returned Err", tool.name);
                    ExitCode::from(1)
                }
                Err(d) => {
                    if json {
                        print!("{}", render_json(&[d], &file, &src));
                    } else {
                        eprintln!("{}", render_human(&d, &file, &src));
                    }
                    ExitCode::from(1)
                }
            }
        }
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
            let lm = LineMap::new(&src);
            let value = |k: &str| args.iter().find_map(|a| a.strip_prefix(k).map(str::to_string));
            let only = match value("--fault=") {
                None => None,
                Some(n) => match n.parse::<usize>() {
                    Ok(n) if n > 0 => Some(n),
                    _ => {
                        eprintln!("`--fault=` takes a call number, counting from 1\n\n{}", USAGE);
                        return ExitCode::from(2);
                    }
                },
            };
            if has("--faults") || only.is_some() {
                return fault_runs(&file, arg, &src, &items, only, value("--test="), json, &lm);
            }
            let native = if has("--jit") { compile(&src, &items) } else { None };
            let results = tato::run_tests_with(&src, &items, native.as_deref());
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

/// `tato test --faults`: each test as written, then once per effect call that can return `Err`, with that call failing.
/// With `only`, just that call's fault run (and no plain run), to repeat one failure.
#[allow(clippy::too_many_arguments)]
fn fault_runs(file: &str, arg: &str, src: &str, items: &[tato::ast::Item], only: Option<usize>, name: Option<String>, json: bool, lm: &LineMap) -> ExitCode {
    let tests: Vec<&tato::ast::Test> = items
        .iter()
        .filter_map(|it| match it {
            tato::ast::Item::Test(t) if name.as_ref().is_none_or(|n| *n == t.name) => Some(t),
            _ => None,
        })
        .collect();
    if tests.is_empty() {
        eprintln!("no test{} in {}", name.map(|n| format!(" named \"{}\"", n)).unwrap_or_default(), file);
        return ExitCode::from(2);
    }
    let (mut runs, mut failed, mut plain_failed) = (0, 0, 0);
    for t in tests {
        let plain = if only.is_none() { Some(tato::run_tests_with(src, items, None).into_iter().find(|r| r.name == t.name).unwrap().result) } else { None };
        let rep = tato::run_faults(src, items, t, only);
        let total = rep.calls.len();
        let at = |s: tato::diag::Span| {
            let (l, c) = lm.line_col(s.start);
            format!("{}:{}:{}", file, l, c)
        };
        let repeat = |n: usize| format!("tato test {} --fault={} '--test={}'", arg, n, t.name.replace('\'', "'\\''"));
        let skipped: Vec<(usize, &tato::interp::EffectCall)> = rep.calls.iter().enumerate().map(|(i, c)| (i + 1, c)).filter(|(_, c)| !c.can_fail).collect();
        let ran = rep.calls.iter().enumerate().filter(|(i, c)| c.can_fail && only.is_none_or(|o| o == i + 1)).count();
        runs += ran;
        failed += rep.failures.len();
        if plain.as_ref().is_some_and(|r| r.is_err()) {
            plain_failed += 1;
        }
        if json {
            let skipped_j: Vec<_> = skipped.iter().map(|(n, c)| serde_json::json!({"call": n, "effect": c.name, "at": at(c.span)})).collect();
            let failures_j: Vec<_> = rep
                .failures
                .iter()
                .map(|(n, d)| serde_json::json!({"call": n, "of": total, "effect": rep.calls[n - 1].name, "at": at(rep.calls[n - 1].span), "diagnostic": to_json(d, file, lm), "repeat": repeat(*n)}))
                .collect();
            let status = if rep.failures.is_empty() && plain.as_ref().is_none_or(|r| r.is_ok()) { "pass" } else { "fail" };
            let mut o =
                serde_json::json!({"test": t.name, "status": status, "faults": {"calls": total, "runs": ran, "skipped": skipped_j, "failed": failures_j}});
            if let Some(Err(d)) = &plain {
                o["diagnostic"] = serde_json::to_value(to_json(d, file, lm)).unwrap();
            }
            println!("{}", o);
            continue;
        }
        match &plain {
            Some(Ok(())) => println!("test \"{}\" ... ok", t.name),
            Some(Err(d)) => {
                println!("test \"{}\" ... FAILED", t.name);
                println!("{}", render_human(d, file, src));
            }
            None => {}
        }
        for (n, c) in &skipped {
            println!("  skipped: call {} of {}, {} at {} (cannot return Err)", n, total, c.name, at(c.span));
        }
        for (n, d) in &rep.failures {
            let c = &rep.calls[n - 1];
            println!("  fault FAILED: call {} of {}, {} at {}, returned Err", n, total, c.name, at(c.span));
            println!("{}", render_human(d, file, src));
            println!("  repeat: {}", repeat(*n));
        }
        if rep.failures.is_empty() {
            println!("  faults ok: {} of {} effect call(s) failed in turn", ran, total);
        }
    }
    if json {
        println!("{{\"summary\":{{\"fault_runs\":{},\"failed\":{},\"ok\":{}}}}}", runs, failed + plain_failed, failed + plain_failed == 0);
    } else {
        println!("fault result: {}. {} fault run(s); {} failed", if failed + plain_failed == 0 { "ok" } else { "FAILED" }, runs, failed + plain_failed);
    }
    if failed + plain_failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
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
