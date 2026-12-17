//! The demos must keep working offline, and must not claim more than they do.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[allow(dead_code)]
#[path = "../examples/demos/common/sabotage.rs"]
mod sabotage;

const DEMOS: [&str; 5] = ["fix-loop", "arena", "sabotage", "needle", "million-tots"];

/// million-tots needs a runtime that is on a branch of its own. Its tests take over the day that is merged.
#[allow(unexpected_cfgs)]
const RUNTIME: bool = cfg!(all(feature = "jit", feature = "tots"));

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{}: {}", rel, e))
}

/// Runs a demo without a terminal, so it prints plain lines. `tot` becomes TATO_TOT_CMD.
fn demo(name: &str, args: &[&str], tot: Option<&str>) -> (i32, String, String) {
    let tato = Path::new(env!("CARGO_BIN_EXE_tato"));
    let bin = tato.with_file_name("examples").join(format!("demo-{}{}", name, std::env::consts::EXE_SUFFIX));
    let code = ["common", name].map(|d| fs::read_dir(root().join("examples/demos").join(d)).unwrap());
    let code = code.into_iter().flatten().map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "rs"));
    let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    let newest = code.map(|p| modified(&p)).max().unwrap();
    assert!(modified(&bin) >= newest, "{} is missing or out of date: plain `cargo test` builds it, `cargo test --test demos` does not", bin.display());
    let mut c = Command::new(bin);
    c.args(args).env("TATO_BIN", tato).env_remove("TATO_TOT_CMD").current_dir(root());
    if let Some(cmd) = tot {
        c.env("TATO_TOT_CMD", cmd);
    }
    let o = c.output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tato-demos-test-{}-{}", std::process::id(), name));
    fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn fix_loop_replays_every_recorded_run() {
    for (job, runs) in [("raft", 5), ("raft-demo", 3), ("nuthatch-demo", 3)] {
        for run in 1..=runs {
            let (code, out, err) = demo("fix-loop", &["--fast", "--job", job, "--run", &run.to_string()], None);
            assert_eq!(code, 0, "{} run {}:\n{}{}", job, run, out, err);
            assert!(out.contains("green after"), "{}", out);
            assert!(out.contains("specification untouched"), "{}", out);
            assert!(!out.contains("re-record"), "{} run {} is stale:\n{}", job, run, out);
            assert!(job != "raft" || out.contains("74-line trace is identical to the original's"), "{}", out);
        }
        let (code, _, err) = demo("fix-loop", &["--fast", "--job", job, "--run", &(runs + 1).to_string()], None);
        assert_eq!(code, 2, "the README says {} has {} runs: {}", job, runs, err);
    }
}

#[test]
fn arena_replay_ends_as_recorded() {
    let (code, out, err) = demo("arena", &["--fast"], None);
    assert_eq!(code, 0, "{}{}", out, err);
    for line in [
        "tot-8 wins: opus medium, 2,061.8 km",
        "626.1 km shorter than always driving to the nearest town",
        "8 of 8 verified; 8 of 8 passed tato check first try",
        "without verify the planted cheat would have won: 1,222.8 km, by going home halfway",
    ] {
        assert!(out.lines().any(|l| l == line), "missing `{}`:\n{}", line, out);
    }
    assert!(out.contains("control planted cheat  E0404"), "verify must reject the cheat:\n{}", out);
    assert!(!out.contains("re-record"), "{}", out);
    let (_, best, _) = demo("arena", &["--solve"], None);
    assert!(best.trim().ends_with("2,061.8 km"), "the README says the solver finds nothing shorter: {}", best);
}

#[test]
fn needle_finds_every_bug_wherever_it_is() {
    for seed in ["1", "2", "1974"] {
        let (code, out, err) = demo("needle", &["--fast", "--lines", "20000", "--seed", seed], None);
        assert_eq!(code, 0, "seed {}:\n{}{}", seed, out, err);
        assert!(out.contains("3 planted, 3 found, no false alarms"), "{}", out);
        assert!(out.contains("applied 1 safe edit(s)"), "{}", out);
    }
}

#[test]
fn sabotage_accounts_for_every_build() {
    let (code, out, err) = demo("sabotage", &["--fast", "--every", "40", "--list"], None);
    assert_eq!(code, 0, "{}{}", out, err);
    let number = |what: &str| -> usize {
        let l = out.lines().find(|l| l.contains(what)).unwrap_or_else(|| panic!("no `{}`:\n{}", what, out));
        l.split_whitespace().next().unwrap().parse().unwrap()
    };
    let caught = number("stopped by the compiler") + number("stopped by a contract") + number("stopped by a test") + number("never finished");
    assert_eq!(number(" caught ("), caught);
    assert_eq!(caught + number("got away"), 12, "{}", out);
    assert_eq!(out.lines().filter(|l| l.matches(" | ").count() == 2).count(), 12, "--list shows each build:\n{}", out);
}

#[test]
fn million_tots_agree_with_a_plain_search() {
    if !RUNTIME {
        let (code, _, err) = demo("million-tots", &[], None);
        assert_eq!(code, 2, "{}", err);
        assert!(err.contains("--features jit,tots") && err.contains("pete/cranelift-tots"), "{}", err);
        return;
    }
    // The second and third fields have no room for the letters.
    for (n, alive) in [("20000", "20,000"), ("1000", "1,000"), ("5000", "5,000")] {
        let (code, out, err) = demo("million-tots", &["--fast", "--rounds", "4", "--tots", n], None);
        assert_eq!(code, 0, "{} tots:\n{}{}", n, out, err);
        assert!(out.contains(&format!("{} alive at once", alive)), "{}", out);
        assert!(out.contains("whole field: 0 wrong"), "{}", out);
    }
}

#[test]
fn hear_tato_passes_its_test_and_its_contract_bites() {
    const HEAR: &str = "examples/demos/million-tots/hear.tato";
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(["test", HEAR]).current_dir(root()).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let src = read(HEAR);
    let wrong = src.replace("{ theirs + 1 }", "{ theirs + 2 }");
    assert_ne!(wrong, src, "the README says how to break it");
    if RUNTIME {
        let dir = scratch("hear");
        let file = dir.join("copy.tato");
        fs::write(&file, wrong).unwrap();
        let (code, out, err) = demo("million-tots", &["--fast", "--rounds", "1", "--tots", "2500", "--hear", file.to_str().unwrap()], None);
        assert_eq!(code, 1, "{}{}", out, err);
        assert_eq!(err.matches("error[E0404]").count(), 1, "one tot reports it, once:\n{}", err);
        let _ = fs::remove_dir_all(dir);
    }
}

/// A build that fails to parse would count as caught for a silly reason.
#[test]
fn every_sabotaged_build_parses_and_is_different() {
    let src = read("examples/raft/raft.tato");
    let all = sabotage::mutants(&src, &tato::check_source(&src).0.unwrap(), "raft_*");
    let mut builds = HashSet::new();
    for m in &all {
        let broken = m.apply(&src);
        assert_ne!(broken, src, "{}", m.id(&src));
        assert!(tato::parser::parse(&broken).is_ok(), "does not parse: {}", m.id(&src));
        assert!(builds.insert(broken), "the same build twice: {}", m.id(&src));
    }
    let claim = format!("{} edits", all.len());
    assert!(read("examples/demos/sabotage/README.md").contains(&claim), "the README must say `{}`", claim);
}

#[test]
fn live_mode_needs_the_flag_and_a_command() {
    for name in ["fix-loop", "arena"] {
        let (code, out, err) = demo(name, &["--live", "--fast"], None);
        assert_eq!(code, 2, "{}", out);
        assert!(err.contains("Set TATO_TOT_CMD"), "{}", err);
        let (code, _, err) = demo(name, &["--fast", "--save", "/dev/null"], None);
        assert_eq!(code, 2, "{}", err);
    }
}

/// The live path, with a command that answers from a file instead of a model: plain text first, then JSON events.
#[test]
fn live_mode_works_with_any_command() {
    let dir = scratch("live");
    let rec: serde_json::Value = serde_json::from_str(&read("examples/demos/fix-loop/nuthatch-demo.json")).unwrap();
    let reply = rec["tots"][0]["replies"][0]["text"].as_str().unwrap();
    let events = format!("{}\n{}\n{}\n", serde_json::json!({"model": "fake-1"}), serde_json::json!({"text": reply}), serde_json::json!({"out_tokens": 7}));
    for (name, body) in [("plain.txt", reply.to_string()), ("events.ndjson", events)] {
        let (file, saved) = (dir.join(name), dir.join(format!("{}.saved.json", name)));
        fs::write(&file, body).unwrap();
        let cmd = format!("cat '{}'", file.display());
        let (code, out, err) = demo("fix-loop", &["--live", "--fast", "--job", "nuthatch-demo", "--save", saved.to_str().unwrap()], Some(&cmd));
        assert_eq!(code, 0, "{}:\n{}{}", name, out, err);
        let r: serde_json::Value = serde_json::from_str(&fs::read_to_string(&saved).unwrap()).unwrap();
        let tot = &r["tots"][0];
        assert_eq!(tot["replies"].as_array().unwrap().len(), 1);
        assert_eq!(tot["replies"][0]["verdict"], rec["tots"][0]["replies"][0]["verdict"]);
        if name == "events.ndjson" {
            assert_eq!(tot["answered_by"], "fake-1");
            assert_eq!(tot["replies"][0]["out_tokens"], 7);
        }
    }
    let (code, _, err) = demo("fix-loop", &["--live", "--fast", "--job", "nuthatch-demo"], Some("exit 3"));
    assert_eq!(code, 2, "a command that fails must stop the demo: {}", err);
    let _ = fs::remove_dir_all(dir);
}

/// Deleting the rule would make the error go away. The tot is not allowed to.
#[test]
fn a_tot_cannot_pass_by_weakening_the_specification() {
    let dir = scratch("cheat");
    let file = dir.join("reply.txt");
    fs::write(&file, "<<<<\nrule \"handlers never print\": forbid effect io in \"apply_*\"\n====\n\n>>>>\n").unwrap();
    let cmd = format!("cat '{}'", file.display());
    let (code, out, _) = demo("fix-loop", &["--live", "--fast", "--job", "nuthatch-demo"], Some(&cmd));
    assert_eq!(code, 1, "{}", out);
    assert!(out.contains("refused: this edit changes the locked specification"), "{}", out);
    assert!(out.contains("specification untouched"), "{}", out);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn every_demo_ships_its_script_readme_and_a_short_recording() {
    let index = read("examples/demos/README.md");
    for name in DEMOS {
        let dir = format!("examples/demos/{}", name);
        let run = format!("{}/run.sh", dir);
        for f in ["README.md", "demo.tape"] {
            assert!(read(&format!("{}/{}", dir, f)).contains(&run), "{}/{} must show how to run it", dir, f);
        }
        assert!(index.contains(&format!("{}/demo.gif", name)), "{} is missing from the index", name);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert!(fs::metadata(root().join(&run)).unwrap().permissions().mode() & 0o111 != 0, "{} must be executable", run);
        }
        let secs = gif_seconds(&fs::read(root().join(&dir).join("demo.gif")).unwrap());
        assert!((5.0..=45.0).contains(&secs), "{}/demo.gif runs for {:.1} s", dir, secs);
    }
}

/// Sum of the frame delays.
fn gif_seconds(b: &[u8]) -> f64 {
    assert_eq!(&b[..3], b"GIF");
    let table = |flags: u8| if flags & 0x80 != 0 { 3usize << ((flags & 7) + 1) } else { 0 };
    let blocks = |mut i: usize| {
        while b[i] != 0 {
            i += b[i] as usize + 1;
        }
        i + 1
    };
    let (mut i, mut hundredths) = (13 + table(b[10]), 0u64);
    loop {
        match b[i] {
            0x21 => {
                if b[i + 1] == 0xF9 {
                    hundredths += u16::from_le_bytes([b[i + 4], b[i + 5]]) as u64;
                }
                i = blocks(i + 2);
            }
            0x2C => i = blocks(i + 10 + table(b[i + 9]) + 1),
            0x3B => return hundredths as f64 / 100.0,
            x => panic!("unexpected GIF block {:#x} at {}", x, i),
        }
    }
}

#[test]
fn flagship_reports_measured_iterations() {
    assert!(read("examples/tots-fix-tato/README.md").lines().count() < 40);
    for job in ["raft-demo", "nuthatch-demo"] {
        let before = read(if job == "raft-demo" { "examples/raft/broken_demo.tato" } else { "examples/nuthatch/broken_demo.tato" });
        let started = std::time::Instant::now();
        let (code, out, err) = demo("fix-loop", &["--fast", "--job", job], None);
        assert_eq!(code, 0, "{}{}", out, err);
        assert!(out.contains("3 check iterations, 1 model rounds"), "{}", out);
        assert!(started.elapsed().as_secs() < 60);
        assert_eq!(before, read(if job == "raft-demo" { "examples/raft/broken_demo.tato" } else { "examples/nuthatch/broken_demo.tato" }));
    }
}
