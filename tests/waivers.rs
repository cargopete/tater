const SOURCE: &str = r#"
rule "pure": forbid effect io in "*"
allow "pure" because "issue/12" until 2027-03-01
fn main() -> Unit uses {io} { io.print("hello") }
"#;

fn codes(src: &str, today: &str) -> Vec<&'static str> {
    tato::check_source_at(src, Some(today)).1.iter().map(|d| d.code).collect()
}

#[test]
fn active_and_expired() {
    assert_eq!(codes(SOURCE, "2027-03-01"), Vec::<&str>::new());
    let expired = codes(SOURCE, "2027-03-02");
    assert!(expired.contains(&"E0601"));
    assert!(expired.contains(&"E0604"));
}

#[test]
fn unused_and_duplicate() {
    assert!(codes(&SOURCE.replace("io.print(\"hello\")", "()").replace(" uses {io}", ""), "2027-03-01").contains(&"E0605"));
    let duplicate = SOURCE.replace("fn main", "allow \"pure\" because \"again\" until 2027-03-01\nfn main");
    assert!(codes(&duplicate, "2027-03-01").contains(&"E0605"));
}

#[test]
fn scoped_to_one_rule_and_function() {
    let extra = format!("{SOURCE}\nfn other() -> Unit uses {{io}} {{ io.print(\"hello\") }}");
    assert_eq!(codes(&extra, "2027-03-01"), vec!["E0601"]);
    let extra = format!("{SOURCE}\nrule \"another\": forbid effect io in \"*\"");
    assert_eq!(codes(&extra, "2027-03-01"), vec!["E0601"]);
}

#[test]
fn required_fields_and_calendar() {
    for old in ["because \"issue/12\"", "until 2027-03-01", "\"pure\" because"] {
        assert!(!codes(&SOURCE.replace(old, ""), "2027-03-01").is_empty());
    }
    for date in ["2027-02-29", "2027-13-01", "2027-3-01"] {
        assert!(codes(&SOURCE.replace("2027-03-01", date), "2027-03-01").contains(&"E0603"));
    }
    assert!(tato::waiver::valid_date("2028-02-29"));
}

#[test]
fn cli_date_and_view() {
    let path = std::env::temp_dir().join(format!("tato-waiver-{}.tato", std::process::id()));
    std::fs::write(&path, SOURCE).unwrap();
    for cmd in ["check", "view"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_tato")).args([cmd, path.to_str().unwrap(), "--today", "2027-03-01"]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        if cmd == "view" {
            assert!(String::from_utf8_lossy(&out.stdout).contains("allow \"pure\" because \"issue/12\" until 2027-03-01"));
        }
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn utc_dates_and_fixer_preserve_active_waivers() {
    assert_eq!(tato::waiver::date_from_unix(0), "1970-01-01");
    assert_eq!(tato::waiver::date_from_unix(951782400), "2000-02-29");
    let (fixed, log) = tato::fix::fix_at(SOURCE, tato::diag::Applicability::Suggested, Some("2027-03-01"));
    assert_eq!(fixed, SOURCE);
    assert!(log.is_empty());
    assert!(tato::check_source(SOURCE).1.iter().any(|d| d.code == "E0603"));
}
