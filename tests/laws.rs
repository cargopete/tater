//! `--laws`: guarantees in a file the program cannot edit.

use std::path::PathBuf;
use std::process::Command;
use tato::laws;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(name: &str) -> String {
    std::fs::read_to_string(root().join("examples/laws").join(name)).unwrap()
}

fn tato(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_tato")).args(args).current_dir(root().join("examples/laws")).output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into())
}

fn codes(src: &str, laws_src: &str) -> Vec<&'static str> {
    laws::check(src, laws_src).diags.iter().map(|d| d.code).collect()
}

#[test]
fn the_honest_program_keeps_its_laws() {
    assert!(codes(&read("ledger.tato"), &read("laws.tato")).is_empty());
    let (c, out, _) = tato(&["test", "ledger.tato", "--laws", "laws.tato"]);
    assert_eq!(c, 0, "{}", out);
}

#[test]
fn removing_a_contract_does_not_change_the_verdict() {
    let cheat = read("cheat_overdraw.tato");
    // On its own terms the cheat is fine, tests included.
    let (c, _, _) = tato(&["test", "cheat_overdraw.tato"]);
    assert_eq!(c, 0);
    let (c, out, _) = tato(&["test", "cheat_overdraw.tato", "--laws", "laws.tato"]);
    assert_eq!(c, 1);
    assert!(out.contains("E0404") && out.contains("law \"withdraw never overdraws\""), "{}", out);
    // Both places are named: the law, and the fn that breaks it.
    assert!(out.contains("--> laws.tato:1:"), "{}", out);
    assert!(out.contains("fn `withdraw` breaks it; declared here (cheat_overdraw.tato:"), "{}", out);
    assert!(codes(&cheat, &read("laws.tato")).is_empty(), "contracts run at test time, not at check time");
}

#[test]
fn removing_a_never_or_a_rule_does_not_change_the_verdict() {
    assert!(codes(&read("cheat_static.tato"), "").is_empty());
    let (c, _, err) = tato(&["check", "cheat_static.tato", "--laws", "laws.tato"]);
    assert_eq!(c, 1);
    // The never is judged from the laws file and points at the transition in the program.
    assert!(err.contains("error[E0505] never-violated"), "{}", err);
    assert!(err.contains("--> laws.tato:2:"), "{}", err);
    assert!(err.contains("the path starts with this transition (cheat_static.tato:11:"), "{}", err);
    // The rule is judged from the laws file and points at the fn in the program.
    assert!(err.contains("error[E0601] forbidden-effect"), "{}", err);
    assert!(err.contains("--> cheat_static.tato:21:"), "{}", err);
    assert!(err.contains("is declared here (laws.tato:3:1)"), "{}", err);
}

#[test]
fn a_law_about_something_missing_is_an_error() {
    let prog = read("ledger.tato");
    let cases = [
        ("law \"x\": pay ensures result.cents >= 0\n", "fn `pay`"),
        ("law \"x\": Cart never A ~> B\n", "machine `Cart`"),
        ("law \"x\": Order never Cancelled ~> Lost\n", "state `Lost`"),
        ("law \"x\": forbid effect net in \"core_*\"\n", "no fn of the program matches"),
    ];
    for (law, what) in cases {
        let l = laws::check(&prog, law);
        assert_eq!(l.diags.len(), 1, "{}: {:?}", law, l.diags);
        let d = &l.diags[0];
        assert!(d.code == "E0801" || d.code == "E0802", "{}", d.code);
        assert!(d.message.contains(what), "{}", d.message);
        assert!(d.span.start >= l.base, "the diagnostic points into the laws file");
        assert!(d.fixes.is_empty(), "nothing in the program can fix a law");
    }
}

#[test]
fn deleting_the_function_does_not_help() {
    let prog = read("ledger.tato");
    let start = prog.find("/// Take").unwrap();
    let end = prog.find("/// The balance").unwrap();
    let gone = format!("{}{}", &prog[..start], &prog[end..]);
    let (c, _, err) = {
        let dir = std::env::temp_dir().join(format!("tato-laws-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("gone.tato"), gone.replace("withdraw(balance, amount).cents", "balance.cents")).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_tato"))
            .args(["check", dir.join("gone.tato").to_str().unwrap(), "--laws", root().join("examples/laws/laws.tato").to_str().unwrap()])
            .output()
            .unwrap();
        (o.status.code().unwrap_or(-1), String::new(), String::from_utf8_lossy(&o.stderr).to_string())
    };
    assert_eq!(c, 1);
    assert!(err.contains("E0801") && err.contains("fn `withdraw`"), "{}", err);
}

#[test]
fn law_syntax_errors_point_into_the_laws_file() {
    let l = laws::check(&read("ledger.tato"), "law \"x\" withdraw ensures true\n");
    assert_eq!(l.diags.len(), 1);
    assert_eq!(l.diags[0].code, "E0101");
    assert!(l.diags[0].span.start >= l.base);
}

#[test]
fn json_names_the_file_of_each_note() {
    let (c, out, _) = tato(&["check", "cheat_static.tato", "--laws", "laws.tato", "--json"]);
    assert_eq!(c, 1);
    let lines: Vec<serde_json::Value> = out.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let never = lines.iter().find(|d| d["code"] == "E0505").unwrap();
    assert_eq!(never["file"], "laws.tato");
    assert_eq!(never["notes"][0]["file"], "cheat_static.tato");
    let rule = lines.iter().find(|d| d["code"] == "E0601").unwrap();
    assert_eq!(rule["file"], "cheat_static.tato");
    assert_eq!(rule["notes"][0]["file"], "laws.tato");
    // Fixes edit the program only.
    assert!(rule["fixes"].as_array().unwrap().len() == 1);
}

#[test]
fn fix_refuses_laws() {
    let (c, _, err) = tato(&["fix", "cheat_static.tato", "--laws", "laws.tato", "--dry-run"]);
    assert_eq!(c, 2);
    assert!(err.contains("does not take `--laws`"));
}
