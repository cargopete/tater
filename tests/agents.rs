//! Offline replay of the examples/agents edit transcripts.
use serde::Deserialize;
use std::fmt::Write;
use std::fs;

#[derive(Deserialize)]
struct Transcript {
    task: String,
    prompt: String,
    rounds: Vec<Round>,
}

#[derive(Deserialize)]
struct Round {
    seen: Vec<String>,
    before: String,
    after: String,
    #[serde(default)]
    safe: bool,
}

fn edit(src: &str, from: &str, to: &str) -> String {
    assert_eq!(src.matches(from).count(), 1, "ambiguous or missing edit: {from}");
    src.replace(from, to)
}

fn diagnostics(src: &str) -> Vec<&'static str> {
    let (items, errors) = tato::check_source(src);
    if !errors.is_empty() {
        return errors.iter().map(|d| d.code).collect();
    }
    let tests = tato::run_tests(src, &items.unwrap());
    assert!(tests.len() >= 2, "missing acceptance tests");
    tests.into_iter().filter_map(|t| t.result.err().map(|d| d.code)).collect()
}

#[test]
fn replay() {
    let tasks: Vec<Transcript> = serde_json::from_str(include_str!("../examples/agents/transcripts.json")).unwrap();
    let mut table = String::from("| Task | Rounds to green | Diagnostics | Fixes | Source tokens |\n|---|---:|---|---:|---:|\n");
    let mut names = std::collections::HashSet::new();
    for Transcript { task, prompt, rounds } in tasks {
        assert!(names.insert(task.clone()) && !prompt.is_empty());
        let green = fs::read_to_string(format!("examples/agents/{task}.tato")).unwrap();
        let mut src = green.clone();
        // Store the runnable program once. Undo the recorded edits to recover the first submission.
        for r in rounds.iter().rev() {
            src = edit(&src, &r.after, &r.before);
        }
        let mut seen = Vec::new();
        for r in &rounds {
            let codes = diagnostics(&src);
            assert!(!codes.is_empty(), "{task} went green early");
            assert_eq!(codes, r.seen, "{task}");
            seen.extend(codes);
            let next = edit(&src, &r.before, &r.after);
            if r.safe {
                assert_eq!(tato::fix_source(&src).0, next, "{task}");
            }
            src = next;
        }
        assert_eq!(src, green);
        assert_eq!(diagnostics(&src), Vec::<&str>::new(), "{task}");
        let tokens = tato::lexer::lex(&src).unwrap().len() - 1; // exclude EOF
        writeln!(table, "| [{task}]({task}.tato) | {} | {} | {} | {tokens} |", rounds.len() + 1, seen.join(", "), rounds.len()).unwrap();
    }
    assert!(names.len() >= 5);
    let path = "examples/agents/results.md";
    if std::env::var_os("UPDATE_AGENT_RESULTS").is_some() {
        fs::write(path, &table).unwrap();
    }
    assert_eq!(fs::read_to_string(path).unwrap(), table);
}
