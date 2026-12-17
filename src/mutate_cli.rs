use std::io::{Read, Write};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

pub fn worker() -> ExitCode {
    let mut src = String::new();
    if std::io::stdin().read_to_string(&mut src).is_err() {
        return ExitCode::from(2);
    }
    let (items, diags) = tato::check_source(&src);
    if !diags.is_empty() {
        return ExitCode::from(1);
    }
    if tato::run_tests(&src, &items.unwrap()).iter().any(|t| t.result.is_err()) {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
fn check(src: &str, limit: Duration) -> std::io::Result<&'static str> {
    let start = Instant::now();
    let mut child =
        Command::new(std::env::current_exe()?).arg("--mutation-worker").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    let mut stdin = child.stdin.take().unwrap();
    let source = src.to_owned();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(source.as_bytes());
    });
    let result = loop {
        if let Some(status) = child.try_wait()? {
            break if status.success() { "survived" } else { "caught" };
        }
        if start.elapsed() >= limit {
            child.kill()?;
            child.wait()?;
            break "timeout";
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let _ = writer.join();
    Ok(result)
}
pub fn run(args: &[String]) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let file = args.first().ok_or("usage: tato mutate <file> [--fn <glob>] [--timeout-ms <milliseconds>]")?;
    let mut glob = "*";
    let mut timeout = 1000;
    let mut i = 1;
    while i < args.len() {
        let value = args.get(i + 1).ok_or("missing option value")?;
        match args[i].as_str() {
            "--fn" => glob = value,
            "--timeout-ms" => timeout = value.parse::<u64>()?,
            _ => return Err("unknown mutate option".into()),
        }
        i += 2;
    }
    if timeout == 0 {
        return Err("timeout must be positive".into());
    }
    let limit = Duration::from_millis(timeout);
    let src = std::fs::read_to_string(file)?;
    let start = Instant::now();
    if check(&src, limit)? != "survived" {
        return Err("baseline checks/tests failed or timed out".into());
    }
    let (items, _) = tato::check_source(&src);
    let mutants = tato::mutate::candidates(&src, &items.unwrap(), glob);
    let mut survivors = 0;
    let mut timeouts = 0;
    for m in &mutants {
        match check(&m.apply(&src), limit)? {
            "survived" => {
                survivors += 1;
                println!(
                    "survivor {}:{}: -{} +{}",
                    m.owner,
                    src[..m.span.start].bytes().filter(|b| *b == b'\n').count() + 1,
                    src[m.span.start..m.span.end].split_whitespace().collect::<Vec<_>>().join(" "),
                    m.replacement.split_whitespace().collect::<Vec<_>>().join(" ")
                );
            }
            "timeout" => {
                timeouts += 1;
                println!("timeout {} at byte {}", m.owner, m.span.start);
            }
            _ => {}
        }
    }
    println!("{survivors}/{} survivors; {timeouts} timeouts; {:.3}s wall time", mutants.len(), start.elapsed().as_secs_f64());
    Ok(if survivors == 0 && timeouts == 0 { ExitCode::SUCCESS } else { ExitCode::from(1) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_deadline_terminates_and_reaps_worker() {
        // The worker is this test executable; it must not outlive the deadline.
        assert_eq!(check("", Duration::ZERO).unwrap(), "timeout");
    }
}
