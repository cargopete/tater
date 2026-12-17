use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;
use tato::diag::{render_human, render_json};

pub fn run(path: &Path, json: bool) -> ExitCode {
    let file = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    let mut previous = None;
    let mut checker = tato::check::CheckCache::default();
    let mut read_error = None;
    #[cfg(not(feature = "jit"))]
    eprintln!("warning: watch is using the interpreter; build with --features jit for native reloads");
    #[cfg(feature = "jit")]
    let mut cache = tato::jit::Cache::default();
    loop {
        match std::fs::read_to_string(path) {
            Ok(src) => {
                read_error = None;
                if previous.as_ref() != Some(&src) {
                    let (items, diags) = checker.check(&src);
                    if !diags.is_empty() {
                        if json {
                            print!("{}", render_json(&diags, &file, &src));
                        } else {
                            for d in &diags {
                                eprintln!("{}", render_human(d, &file, &src));
                            }
                            eprintln!("{} error(s) in {}", diags.len(), file);
                        }
                    } else if let Some(items) = items {
                        #[cfg(feature = "jit")]
                        let native = match tato::jit::Jit::compile_cached(&src, &items, &mut cache) {
                            Ok(jit) => Some(jit),
                            Err(e) => {
                                eprintln!("warning: JIT unavailable: {}", e);
                                None
                            }
                        };
                        let mut it = tato::interp::Interp::new(&src, &items);
                        it.echo = true;
                        #[cfg(feature = "jit")]
                        {
                            it.native = native.as_ref().map(|j| j as &dyn tato::interp::Native);
                        }
                        match it.run_main() {
                            Ok(v) if v != tato::interp::Value::Unit => println!("=> {}", v.debug()),
                            Ok(_) => (),
                            Err(d) => {
                                if json {
                                    print!("{}", render_json(&[d], &file, &src));
                                } else {
                                    eprintln!("{}", render_human(&d, &file, &src));
                                }
                            }
                        }
                    }
                    let _ = std::io::stdout().flush();
                    let _ = std::io::stderr().flush();
                    previous = Some(src);
                }
            }
            Err(e) => {
                let message = e.to_string();
                if read_error.as_ref() != Some(&message) {
                    eprintln!("cannot read {}: {}", path.display(), e);
                    read_error = Some(message);
                }
                previous = None;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
