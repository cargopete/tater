use tato::{check_source, run_tests};

#[test]
fn core_bindings() {
    let src = r#"
test "core" {
    assert(text.slice("aé🙂z", 1, 3) == "é🙂");
    assert(text.slice("abc", -3, 99) == "abc");
    assert(text.slice("abc", 2, 1) == "");
    assert(text.find("é🙂z", "z") == Some(2));
    assert(text.find("abc", "x") == None);
    assert(text.split("a,,b", ",") == ["a", "", "b"]);
    assert(text.to_int("-42") == Some(-42));
    assert(text.to_int("9223372036854775808") == None);
    assert(text.to_int(" 1") == None);
    assert(list.concat([1], [2]) == [1, 2]);
    assert(list.slice([1, 2, 3], 1, 9) == [2, 3]);
    assert(list.slice([1], 3, 9) == []);
    assert(list.set([1, 2], 1, 9) == Some([1, 9]));
    assert(list.set([1], -1, 9) == None);
    assert(list.set([1], 1, 9) == None);
    assert(list.sort([3, -1, 3]) == [-1, 3, 3]);
    assert(list.sort(["z", "a"]) == ["a", "z"]);
    let m = map.put(map.empty(), "a", 1);
    let n = map.put(m, "a", 2);
    assert(map.get(m, "a") == Some(1));
    assert(map.get(n, "a") == Some(2));
    assert(map.get(n, "b") == None);
    assert(map.keys(map.put(n, "b", 3)) == ["a", "b"]);
    assert(map.keys(map.remove(n, "a")) == []);
    assert(map.get(map.put(map.empty(), 2, "two"), 2) == Some("two"))
}
"#;
    let (items, diags) = check_source(src);
    assert!(diags.is_empty(), "{diags:?}");
    for result in run_tests(src, &items.unwrap()) {
        assert!(result.result.is_ok(), "{:?}", result.result);
    }
}

#[test]
fn rejects_invalid_collection_types() {
    for expr in [
        "map.put(map.empty(), true, 1)",
        "map.get(map.put(map.empty(), 1, 2), \"x\")",
        "map.put(map.put(map.empty(), 1, 2), 3, false)",
        "list.concat([1], [true])",
        "list.set([1], 0, true)",
        "list.sort([true])",
    ] {
        let src = format!("test \"bad\" {{ let x = {expr}; }}");
        assert!(check_source(&src).1.iter().any(|d| d.code == "E0201"), "{src}");
    }
    assert!(check_source("fn bad(x: Map<Bool, Int>) -> Unit { () }").1.iter().any(|d| d.code == "E0201"));
}

#[test]
fn map_json_boundary() {
    use serde_json::json;
    use tato::ast::Item;
    use tato::schema::{encode, Types};
    let (items, diags) = check_source("fn identity(m: Map<Text, Int>) -> Map<Text, Int> { m }");
    assert!(diags.is_empty(), "{diags:?}");
    let items = items.unwrap();
    let Item::Fn(f) = &items[0] else { panic!("expected function") };
    let types = Types::new(&items);
    let ty = &f.params[0].ty;
    let json = json!([["a", 1], ["b", 2]]);
    assert_eq!(encode(&types.decode(ty, &json, "m").unwrap()), json);
    for invalid in [json!([["a", 1], ["a", 2]]), json!([[1, 2]]), json!([["a"]]), json!({"a": 1})] {
        assert!(types.decode(ty, &invalid, "m").is_err(), "{invalid}");
    }
}
