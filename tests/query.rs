const RAFT: &str = include_str!("../examples/raft/raft.tato");

#[test]
fn raft_goldens() {
    for (op, arg, golden) in [
        ("outline", None, include_str!("golden/query/outline.txt")),
        ("def", Some("majority"), include_str!("golden/query/def.txt")),
        ("refs", Some("majority"), include_str!("golden/query/refs.txt")),
        ("callers", Some("majority"), include_str!("golden/query/callers.txt")),
        ("type-at", Some("81:39"), include_str!("golden/query/type-at.txt")),
        ("find", Some("(Int, Int) -> Int"), include_str!("golden/query/find.txt")),
    ] {
        assert!(!golden.is_empty(), "{op}");
        assert_eq!(tato::query::run(RAFT, op, arg, false, false, usize::MAX).unwrap(), golden);
    }
}

#[test]
fn checked_calls_errors_cycles_and_limits() {
    let src = "fn a() -> Int { b() } fn b() -> Int { a() } fn bad() -> Int { true } test \"use\" { assert(a() == 1) }";
    let query = |op, all, json, limit| tato::query::run(src, op, Some("a"), all, json, limit).unwrap();
    assert!(query("refs", false, false, 100).contains("[test]"));
    let direct: serde_json::Value = serde_json::from_str(&query("callers", false, true, 100)).unwrap();
    let transitive: serde_json::Value = serde_json::from_str(&query("callers", true, true, 100)).unwrap();
    assert_eq!(direct["items"].as_array().unwrap().len(), 2);
    assert_eq!(transitive["items"].as_array().unwrap().len(), 3);
    assert_eq!(query("refs", false, false, 1), "... 2 item(s) omitted\n");
    assert!(tato::query::run(src, "type-at", Some("1:1"), false, false, 0).is_err());
}

#[test]
fn shadowed_names_are_not_calls() {
    let src = "fn a() -> Int { 1 } fn b(a: Int) -> Int { a() }";
    assert_eq!(tato::query::run(src, "refs", Some("a"), false, false, 100).unwrap(), "");
}
