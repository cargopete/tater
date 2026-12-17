use tato::{check_source, interp::Interp};

fn eval(expression: &str, ty: &str) -> String {
    let source = format!("fn main() -> {ty} {{ {expression} }}");
    let (items, diagnostics) = check_source(&source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    Interp::new(&source, &items.unwrap()).run_main().unwrap().to_string()
}

#[test]
fn rfc4648_vectors() {
    for (plain, encoded) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg=="), ("fooba", "Zm9vYmE="), ("foobar", "Zm9vYmFy")] {
        assert_eq!(eval(&format!("encoding.base64_encode({plain:?})"), "Text"), encoded);
        assert_eq!(eval(&format!("encoding.base64_decode({encoded:?})"), "Result<Text, Text>"), format!("Ok({plain:?})"));
    }
}

#[test]
fn round_trips_and_bytes() {
    for text in ["", "hello", "é🦀 /?&=+%"] {
        for codec in ["hex", "url", "base64"] {
            assert_eq!(eval(&format!("encoding.{codec}_decode(encoding.{codec}_encode({text:?}))"), "Result<Text, Text>"), format!("Ok({text:?})"));
        }
        assert_eq!(eval(&format!("encoding.utf8_decode(encoding.utf8_encode({text:?}))"), "Result<Text, Text>"), format!("Ok({text:?})"));
    }
    assert_eq!(eval("encoding.hex_encode(\"é\")", "Text"), "c3a9");
    assert_eq!(eval("encoding.hex_decode(\"C3A9\")", "Result<Text, Text>"), "Ok(\"é\")");
    assert_eq!(eval("encoding.url_encode(\"a +/~\")", "Text"), "a%20%2B%2F~");
    assert_eq!(eval("encoding.url_decode(\"a+b%2f\")", "Result<Text, Text>"), "Ok(\"a+b/\")");
    assert_eq!(eval("encoding.utf8_encode(\"é\")", "List<Int>"), "[195, 169]");
}

#[test]
fn malformed_input_is_a_result() {
    for (codec, inputs) in [("base64", vec!["!", "Zg", "Zh==", "Zg===", "/w=="]), ("hex", vec!["0", "gg", "ff"]), ("url", vec!["%", "%0", "%gg", "%ff"])] {
        for input in inputs {
            assert_eq!(eval(&format!("is_err(encoding.{codec}_decode({input:?}))"), "Bool"), "true");
        }
    }
    for bytes in ["[-1]", "[256]", "[255]", "[192, 128]", "[240, 159]"] {
        assert_eq!(eval(&format!("is_err(encoding.utf8_decode({bytes}))"), "Bool"), "true");
    }
}

#[test]
fn signatures_are_checked() {
    for expression in ["encoding.hex_encode(1)", "encoding.url_decode([])", "encoding.utf8_decode([true])", "encoding.base64_encode()"] {
        let (_, diagnostics) = check_source(&format!("fn main() -> Text {{ {expression} }}"));
        assert!(!diagnostics.is_empty());
    }
}
