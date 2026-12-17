use std::process::Command;

#[test]
fn examples_check_and_run() {
    for (topic, text) in tato::guide::TOPICS {
        let mut lines = text.lines();
        while let Some(line) = lines.next() {
            if !line.starts_with("```") {
                continue;
            }
            let annotation = line.strip_prefix("```tato").expect("all guide fences must be checked tato").trim();
            let mut source = String::new();
            loop {
                let line = lines.next().expect("closed example fence");
                if line == "```" {
                    break;
                }
                source.push_str(line);
                source.push('\n');
            }
            let (items, diagnostics) = tato::check_source(&source);
            if annotation.is_empty() {
                assert!(diagnostics.is_empty(), "{topic}: {diagnostics:?}");
                for test in tato::run_tests(&source, &items.unwrap()) {
                    assert!(test.result.is_ok(), "{topic}: {}: {:?}", test.name, test.result);
                }
            } else {
                assert!(tato::explain::lookup(annotation).is_some(), "unknown expected code {annotation}");
                assert!(diagnostics.iter().any(|d| d.code == annotation), "{topic}: expected {annotation}: {diagnostics:?}");
            }
        }
    }
}

#[test]
fn cli_guide_and_topics() {
    let run = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(std::env::temp_dir()).output().unwrap();
    let full = run(&["guide"]);
    assert!(full.status.success());
    assert!(full.stderr.is_empty());
    assert_eq!(String::from_utf8(full.stdout.clone()).unwrap(), tato::guide::render(None).unwrap());
    assert!(full.stdout.len() <= 8_000, "guide exceeds 8 KB: {} bytes", full.stdout.len());
    for (topic, text) in tato::guide::TOPICS {
        let output = run(&["guide", topic]);
        assert!(output.status.success());
        assert_eq!(output.stdout, text.as_bytes());
        assert!(output.stderr.is_empty());
    }
    for args in [vec!["guide", "missing"], vec!["guide", "syntax", "extra"], vec!["guide", "--json"]] {
        let output = run(&args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        for (topic, _) in tato::guide::TOPICS {
            assert!(error.contains(topic));
        }
    }
}
