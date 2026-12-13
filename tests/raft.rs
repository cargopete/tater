//! The examples/raft showcase: the Raft core must check, test and run clean through the same library path
//! the CLI uses, its runtime contracts must catch broken invariants, and broken_demo.tato must stay broken
//! with a stable JSON snapshot.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use tato::{check_source, fix_source, run_tests};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    fs::read_to_string(root().join(rel)).unwrap()
}

fn tato(args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato"))
        .args(args)
        .current_dir(root())
        .output()
        .unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into(),
    )
}

fn codes(src: &str) -> Vec<&'static str> {
    check_source(src).1.iter().map(|d| d.code).collect()
}

const RAFT: &str = "examples/raft/raft.tato";
const BROKEN: &str = "examples/raft/broken_demo.tato";

#[test]
fn raft_checks_tests_and_runs() {
    let src = read(RAFT);
    let (items, diags) = check_source(&src);
    assert!(diags.is_empty(), "{:?}", diags);
    let items = items.unwrap();
    let results = run_tests(&src, &items);
    assert_eq!(results.len(), 10);
    for r in &results {
        assert!(r.result.is_ok(), "test {} failed: {:?}", r.name, r.result);
    }
    let mut i = tato::interp::Interp::new(&src, &items);
    assert_eq!(i.run_main().unwrap().to_string(), "Ok(())");
    let out = i.output.join("\n");
    for line in [
        "  n1 wins term 1 with 2/3 votes and becomes leader",
        "  n2 wins term 2 with 2/3 votes and becomes leader",
        "  n1 steps down: it led term 1, now sees term 2",
        "  n1 truncates uncommitted [x=99@t1] from index 2",
        "  n1 refuses n3 in term 3: candidate log 2@t2 is behind 3@t2 (election restriction)",
        "  n3 has no entry 3@t2, tells n1 to back up",
        "  n1 backs next[n3] up to 3 and retries",
        "  n1 has y=3@t2 on 2/3 servers but will not commit it by counting: it is from term 2, not 4 (Figure 8)",
        "  n1 commits through index 4 (on 2/3 servers), kv {x=2, y=3, z=4}",
        "  n2 steps down: it led term 2, now sees term 4",
        "  | n1 LEADER t4 log [x=1@t1, x=2@t2, y=3@t2, z=4@t4] commit 4 kv {x=2, y=3, z=4}",
        "  | n2 follower t4 log [x=1@t1, x=2@t2, y=3@t2, z=4@t4] commit 4 kv {x=2, y=3, z=4}",
        "  | n3 follower t4 log [x=1@t1, x=2@t2, y=3@t2, z=4@t4] commit 4 kv {x=2, y=3, z=4}",
        "48 messages delivered, 11 lost to partitions; Figure 3 safety checked after every delivery",
    ] {
        assert!(out.lines().any(|l| l == line), "missing line: {}\n---\n{}", line, out);
    }
    assert_eq!(out.matches("    lost: ").count(), 11);
}

#[test]
fn raft_cli_exit_codes_and_determinism() {
    assert_eq!(tato(&["check", RAFT]).0, 0);
    let (c, out) = tato(&["test", RAFT]);
    assert_eq!(c, 0);
    assert!(out.contains("test result: ok. 10 passed; 0 failed"));
    let (c, first) = tato(&["run", RAFT]);
    assert_eq!(c, 0);
    assert!(first.ends_with("=> Ok(())\n"));
    assert_eq!(
        tato(&["run", RAFT]).1,
        first,
        "the simulation must be deterministic"
    );
    let (c, out) = tato(&["view", RAFT, "--mermaid"]);
    assert_eq!(c, 0);
    assert_eq!(out.matches("```mermaid").count(), 3);
    assert!(out.contains("  Leader --> Follower: higher_term\n"));
    assert!(out.contains("  never Granted ~> Open\n"));
    assert!(out.contains("  never Committed ~> Truncated\n"));
    assert!(out.contains(
        "rule \"consensus core never reads the clock\": forbid effect time in \"raft_*\""
    ));
}

/// Runtime contracts: term regression, an illegal leader promotion, committing an entry that is not in
/// the log, and a split-brain cluster are all caught (E0403 / E0404).
#[test]
fn raft_contracts_fire() {
    let src = read(RAFT);
    let split = "let a = with_term(new_node(1, 3), Role.Leader, 1, 1, Ballot.Granted, [1, 2]); \
                 let b = with_term(new_node(2, 3), Role.Leader, 1, 2, Ballot.Granted, [2, 3]); \
                 let c = Cluster { nodes: [a, b, new_node(3, 3)], inbox: [], down: [], trace: [], delivered: 0, dropped: 0 }; \
                 sim_deliver(c, Vote(VoteResp { term: 1, from: 3, to: 1, granted: true }))?; ()";
    for (body, code) in [
        ("raft_adopt_term(new_node(1, 3), 0)?; ()", "E0403"),
        ("raft_become_leader(new_node(1, 3))?; ()", "E0403"),
        ("raft_commit_to(new_node(1, 3), 1)?; ()", "E0403"),
        (split, "E0404"),
    ] {
        let prog = format!("{}\ntest \"contract probe\" {{ {} }}\n", src, body);
        let (items, d) = check_source(&prog);
        assert!(d.is_empty(), "{:?}", d);
        let items = items.unwrap();
        let r = run_tests(&prog, &items)
            .into_iter()
            .find(|t| t.name == "contract probe")
            .unwrap();
        assert_eq!(r.result.unwrap_err().code, code, "{}", body);
    }
}

#[test]
fn raft_broken_demo_json_matches_golden() {
    let (c, out) = tato(&["check", "--json", BROKEN]);
    assert_eq!(c, 1);
    assert_eq!(out, read("tests/golden/raft_broken_demo.json"));
    assert_eq!(
        codes(&read(BROKEN)),
        vec!["E0505", "E0505", "E0601", "E0301", "E0301", "E0204"]
    );
    assert!(
        out.contains("`never Granted ~> Open` is violated by the path Granted --restart--> Open")
    );
    assert!(out.contains(
        "`never Committed ~> Truncated` is violated by the path Committed --overwrite--> Truncated"
    ));
}

/// `tato fix` applies only the one mechanical fix; the machine, rule and match violations need a human.
#[test]
fn raft_broken_demo_fix_round_trip() {
    let src = read(BROKEN);
    let (fixed, n) = fix_source(&src);
    assert_eq!(n, 1);
    assert!(fixed.contains("fn trace(line: Text) -> Unit uses {io} {"));
    assert!(
        !fixed.contains("uses {time}"),
        "the rule-blocked fix must not be applied"
    );
    assert_eq!(
        codes(&fixed),
        vec!["E0505", "E0505", "E0601", "E0301", "E0204"]
    );
    let (c, out) = tato(&["fix", "--dry-run", BROKEN]);
    assert_eq!(c, 1);
    assert!(out.ends_with("1 safe edit(s) would be applied\n"));
}
