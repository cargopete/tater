//! The examples/nuthatch showcase: the indexer must check, test and run clean through the same
//! library path the CLI uses, and broken_demo.tater must stay broken with a stable JSON snapshot.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use tater::{check_source, fix_source, run_tests};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    fs::read_to_string(root().join(rel)).unwrap()
}

fn tater(args: &[&str]) -> (i32, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tater")).args(args).current_dir(root()).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into())
}

fn codes(src: &str) -> Vec<&'static str> {
    check_source(src).1.iter().map(|d| d.code).collect()
}

const INDEXER: &str = "examples/nuthatch/indexer.tater";
const BROKEN: &str = "examples/nuthatch/broken_demo.tater";

#[test]
fn indexer_checks_tests_and_runs() {
    let src = read(INDEXER);
    let (items, diags) = check_source(&src);
    assert!(diags.is_empty(), "{:?}", diags);
    let items = items.unwrap();
    let results = run_tests(&src, &items);
    assert_eq!(results.len(), 7);
    for r in &results {
        assert!(r.result.is_ok(), "test {} failed: {:?}", r.name, r.result);
    }
    let mut i = tater::interp::Interp::new(&src, &items);
    assert_eq!(i.run_main().unwrap().to_string(), "Ok(())");
    let out = i.output.join("\n");
    assert!(out.contains("balances (USDC), supply 7950000:"));
    assert!(out.contains("  order 1 BUY ETH-5K-Q1 @4200 filled 100000/100000 Filled"));
    assert!(out.contains("  order 2 SELL FED-CUT-MAR @6100 filled 0/20000 Cancelled"));
    assert!(out.contains("  order 3 BUY FED-CUT-MAR @4700 filled 120000/300000 PartiallyFilled"));
    assert!(out.contains("[alert] REJECT order 2: OrderState: no transition `fill_part` from `Cancelled`"));
    assert!(out.contains("[alert] ODDS   FED-CUT-MAR 6100 -> 4700 bps"));
    assert_eq!(out.matches("[alert] ").count(), 9);
    assert_eq!(out.matches("[net.post stub] would POST").count(), 5, "rejections and reorgs are not posted");
}

#[test]
fn indexer_cli_exit_codes() {
    assert_eq!(tater(&["check", INDEXER]).0, 0);
    let (c, out) = tater(&["test", INDEXER]);
    assert_eq!(c, 0);
    assert!(out.contains("test result: ok. 7 passed; 0 failed"));
    let (c, out) = tater(&["run", INDEXER]);
    assert_eq!(c, 0);
    assert!(out.ends_with("=> Ok(())\n"));
    let (c, out) = tater(&["view", INDEXER, "--mermaid"]);
    assert_eq!(c, 0);
    assert!(out.contains("Cancelled --> [*]"));
}

/// Calling a handler outside the guarded replay core trips its contracts at runtime.
#[test]
fn indexer_contracts_fire() {
    let src = read(INDEXER);
    for (body, code) in [
        ("let o = Order { id: 1, market: \"M\", side: Buy, price: 1, size: 5, filled: 4, state: OrderState.PartiallyFilled }; apply_fill(o, 2)?; ()", "E0403"),
        ("apply_transfer(genesis().ledger, \"0xA11CE\", \"0xB0B\", 0)?; ()", "E0403"),
        ("set_balance([], \"x\", 0 - 1, 0, false, []); ()", "E0403"),
    ] {
        let prog = format!("{}\ntest \"contract probe\" {{ {} }}\n", src, body);
        let (items, d) = check_source(&prog);
        assert!(d.is_empty(), "{:?}", d);
        let items = items.unwrap();
        let r = run_tests(&prog, &items).into_iter().find(|t| t.name == "contract probe").unwrap();
        assert_eq!(r.result.unwrap_err().code, code, "{}", body);
    }
}

#[test]
fn broken_demo_json_matches_golden() {
    let (c, out) = tater(&["check", "--json", BROKEN]);
    assert_eq!(c, 1);
    assert_eq!(out, read("tests/golden/nuthatch_broken_demo.json"));
    assert_eq!(codes(&read(BROKEN)), vec!["E0601", "E0301", "E0301", "E0204"]);
}

/// `tater fix` applies only the one mechanical fix; the rule violation and the missing arm need a human.
#[test]
fn broken_demo_fix_round_trip() {
    let src = read(BROKEN);
    let (fixed, n) = fix_source(&src);
    assert_eq!(n, 1);
    assert!(fixed.contains("uses {io, net} {"));
    assert_eq!(codes(&fixed), vec!["E0601", "E0301", "E0204"]);
}

/// E0301's fix is `safe` unless a `forbid` rule bans that effect for the fn, then it is `suggested`.
#[test]
fn effect_fix_downgraded_when_a_rule_forbids_it() {
    let base = "fn p() -> Unit uses {io} { io.print(1) }\nfn apply_x() -> Unit { p() }\n";
    let d = check_source(base).1;
    assert_eq!(d[0].fixes[0].applicability, tater::diag::Applicability::Safe);
    let ruled = format!("rule \"pure\": forbid effect io in \"apply_*\"\n{}", base);
    let d = check_source(&ruled).1;
    let e = d.iter().find(|d| d.code == "E0301").unwrap();
    assert_eq!(e.fixes[0].applicability, tater::diag::Applicability::Suggested);
    assert!(e.notes.iter().any(|n| n.0.contains("would violate rule \"pure\"")));
    let other = format!("rule \"pure\": forbid effect net in \"apply_*\"\n{}", base);
    let d = check_source(&other).1;
    assert_eq!(d[0].fixes[0].applicability, tater::diag::Applicability::Safe);
}
