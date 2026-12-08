//! Hostile input (#682, BUILD-066): the limits, and that nothing panics, recurses without a bound or cuts the text.

use serde_yaml::{Number, Value};

fn err_of(text: &str) -> serde_yaml::Error {
    serde_yaml::from_str::<Value>(text).expect_err("this text is refused")
}

fn nested_flow(depth: usize) -> String {
    format!("{}1{}", "[".repeat(depth), "]".repeat(depth))
}

fn depth_of(value: &Value) -> usize {
    let mut depth = 0;
    let mut at = value;
    while let Value::Sequence(items) = at {
        depth += 1;
        at = &items[0];
    }
    depth
}

// spec: BUILD-066
#[test]
fn build_066_hostile_depth_128_is_read_and_129_is_refused_in_flow_style() {
    let ok = serde_yaml::from_str::<Value>(&nested_flow(128)).unwrap();
    assert_eq!(depth_of(&ok), 128);
    let err = err_of(&nested_flow(129));
    assert!(err.to_string().contains("recursion limit exceeded"), "{err}");
    assert!(err.location().is_some());
}

// spec: BUILD-066
#[test]
fn build_066_hostile_very_deep_flow_nesting_is_an_error_not_a_stack_overflow() {
    for depth in [1_000, 100_000, 1_000_000] {
        let err = err_of(&nested_flow(depth));
        assert!(err.to_string().contains("recursion limit exceeded"), "{depth}: {err}");
        // never closed
        assert!(serde_yaml::from_str::<Value>(&"[".repeat(depth)).is_err());
        assert!(serde_yaml::from_str::<Value>(&"{a:".repeat(depth)).is_err());
        assert!(serde_yaml::from_str::<Value>(&"[{a: ".repeat(depth)).is_err());
    }
}

// spec: BUILD-066
#[test]
fn build_066_hostile_deep_block_nesting_is_an_error() {
    let sequence = |n: usize| (0..n).map(|i| format!("{}-\n", " ".repeat(i))).collect::<String>() + &" ".repeat(n) + "- x\n";
    let ok = serde_yaml::from_str::<Value>(&sequence(127)).unwrap();
    assert_eq!(depth_of(&ok), 128);
    let err = err_of(&sequence(128));
    assert!(err.to_string().contains("recursion limit exceeded"), "{err}");
    assert!(serde_yaml::from_str::<Value>(&sequence(2_000)).is_err());

    let mapping = |n: usize| (0..n).map(|i| format!("{}k:\n", " ".repeat(i))).collect::<String>() + &" ".repeat(n) + "k: x\n";
    assert!(serde_yaml::from_str::<Value>(&mapping(127)).is_ok());
    assert!(err_of(&mapping(128)).to_string().contains("recursion limit exceeded"));
    assert!(serde_yaml::from_str::<Value>(&mapping(2_000)).is_err());

    // the same on one line: `- - - - …`
    assert!(err_of(&format!("{}x", "- ".repeat(5_000))).to_string().contains("recursion limit exceeded"));
}

// spec: BUILD-066
#[test]
fn build_066_hostile_a_deep_value_drops_without_a_stack_overflow() {
    let mut deep = Value::Null;
    for _ in 0..128 {
        deep = Value::Sequence(vec![deep]);
    }
    drop(deep);
    // and what the deserializer builds from aliases is bound by the same depth
    let mut text = String::from("a0: &a0 [x]\n");
    for i in 1..300 {
        text.push_str(&format!("a{i}: &a{i} [*a{}]\n", i - 1));
    }
    let err = err_of(&text);
    assert!(err.to_string().contains("recursion limit exceeded"), "{err}");
}

// spec: BUILD-066
#[test]
fn build_066_hostile_an_alias_bomb_hits_the_work_limit_in_a_value_too() {
    let mut text = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n");
    for i in 1..12 {
        text.push_str(&format!("a{i}: &a{i} [{}]\n", vec![format!("*a{}", i - 1); 10].join(", ")));
    }
    let err = err_of(&text);
    assert!(err.to_string().contains("repetition limit exceeded"), "{err}");
    // as a map bomb
    let mut text = String::from("m0: &m0 {k1: x, k2: x, k3: x}\n");
    for i in 1..14 {
        text.push_str(&format!("m{i}: &m{i} {{k1: *m{}, k2: *m{}, k3: *m{}}}\n", i - 1, i - 1, i - 1));
    }
    assert!(err_of(&text).to_string().contains("repetition limit exceeded"));
    // one anchor used a few times is fine
    let ok = serde_yaml::from_str::<Value>("base: &b {x: 1, y: [1, 2, 3]}\nuse1: *b\nuse2: *b\nuse3: [*b, *b]\n").unwrap();
    assert_eq!(ok.get("use3").and_then(Value::as_sequence).map(Vec::len), Some(2));
}

// spec: BUILD-066
#[test]
fn build_066_hostile_an_alias_to_a_big_text_is_counted_by_its_size() {
    // 300 copies of a 2 MB text would be 600 MB if they were built
    let big = "x".repeat(2_000_000);
    let mut text = format!("a: &a {big}\nb:\n");
    for _ in 0..300 {
        text.push_str("  - *a\n");
    }
    let err = serde_yaml::from_str::<Value>(&text).unwrap_err();
    assert!(err.to_string().contains("repetition limit exceeded"), "{err}");
    // a few are fine
    let mut text = format!("a: &a {big}\nb:\n");
    for _ in 0..3 {
        text.push_str("  - *a\n");
    }
    assert!(serde_yaml::from_str::<Value>(&text).is_ok());
}

// spec: BUILD-066
#[test]
fn build_066_hostile_a_huge_scalar_is_read() {
    let big = "ab ".repeat(4_000_000);
    let text = format!("k: {}\n", big.trim_end());
    let value = serde_yaml::from_str::<Value>(&text).unwrap();
    assert_eq!(value.get("k").and_then(Value::as_str).map(str::len), Some(big.trim_end().len()));
    // quoted, and as a block scalar
    let quoted = format!("k: \"{}\"\n", big.trim_end());
    assert!(serde_yaml::from_str::<Value>(&quoted).is_ok());
    let block = format!("k: |\n  {}\n", big.trim_end());
    assert!(serde_yaml::from_str::<Value>(&block).is_ok());
}

// spec: BUILD-066
#[test]
fn build_066_hostile_a_long_document_of_a_real_size_is_read() {
    // a bibliography of several MB
    let mut text = String::new();
    for i in 0..20_000 {
        text.push_str(&format!("entry-{i}:\n    type: Article\n    title: A title of entry number {i}, with more words\n    author:\n        - Surname {i}, Given\n        - Other, Person\n    date: {}\n    parent:\n        type: Periodical\n        title: Journal {}\n", 1900 + i % 120, i % 50));
    }
    assert!(text.len() > 4_000_000, "{}", text.len());
    let value = serde_yaml::from_str::<Value>(&text).unwrap();
    assert_eq!(value.as_mapping().map(|m| m.len()), Some(20_000));
    assert_eq!(value.get("entry-19999").and_then(|e| e.get("date")), Some(&Value::Number(Number::from(1900u64 + 19_999 % 120))));
    // with an anchor for the periodical and an alias in every entry
    let mut text = String::from("journal: &j {type: Periodical, title: The Journal}\n");
    for i in 0..30_000 {
        text.push_str(&format!("e{i}:\n    type: Article\n    parent: *j\n"));
    }
    assert_eq!(serde_yaml::from_str::<Value>(&text).unwrap().as_mapping().map(|m| m.len()), Some(30_001));
}

// spec: BUILD-066
#[test]
fn build_066_hostile_a_nul_byte_is_an_error_with_a_place() {
    let err = err_of("a: b\0c\n");
    assert!(err.to_string().contains("NUL"), "{err}");
    let location = err.location().unwrap();
    assert_eq!((location.line(), location.column(), location.index()), (1, 5, 4));
    let err = serde_yaml::from_slice::<Value>(b"a: 1\nb: 2\n\0").unwrap_err();
    let location = err.location().unwrap();
    assert_eq!((location.line(), location.column(), location.index()), (3, 1, 10));
    // never a silent cut: the text before the NUL is not read as a whole document
    assert!(serde_yaml::from_str::<Value>("a: 1\n\0b: 2\n").is_err());
    assert!(serde_yaml::from_str::<Value>("\0").is_err());
    assert!(serde_yaml::from_str::<Value>("a: \"x\0y\"\n").is_err());
    assert!(serde_yaml::from_str::<Value>("# comment \0\na: 1\n").is_err());
    // the escape for a NUL is fine and gives the character
    assert_eq!(serde_yaml::from_str::<String>("\"a\\0b\"").unwrap(), "a\0b");
}

// spec: BUILD-066
#[test]
fn build_066_hostile_invalid_utf8_is_an_error_with_a_place_and_never_cuts_the_text() {
    let err = serde_yaml::from_slice::<Value>(b"a: \xff\n").unwrap_err();
    assert!(err.to_string().contains("UTF-8"), "{err}");
    let location = err.location().unwrap();
    assert_eq!((location.line(), location.column(), location.index()), (1, 4, 3));

    // multibyte text before the bad byte: the index is in bytes, the column in characters
    let mut bytes = "é: ünï\nx: ".as_bytes().to_vec();
    let at = bytes.len();
    bytes.extend([0xC3, 0x28]);
    let location = serde_yaml::from_slice::<Value>(&bytes).unwrap_err().location().unwrap();
    assert_eq!((location.line(), location.column(), location.index()), (2, 4, at));

    // a multibyte character cut at the end
    let mut bytes = b"k: ".to_vec();
    bytes.extend(&"日".as_bytes()[..2]);
    assert!(serde_yaml::from_slice::<Value>(&bytes).is_err());
    // UTF-16 is not read (serde_yaml's parser would guess it)
    assert!(serde_yaml::from_slice::<Value>(&[0xFF, 0xFE, b'a', 0, b':', 0, b' ', 0, b'1', 0]).is_err());
}

// spec: BUILD-066
#[test]
fn build_066_hostile_lone_anchors_tags_and_markers() {
    assert_eq!(serde_yaml::from_str::<Value>("&a").unwrap(), Value::Null);
    assert_eq!(serde_yaml::from_str::<Value>("&a\n").unwrap(), Value::Null);
    assert_eq!(serde_yaml::from_str::<Value>("key: &a\nother: *a\n").unwrap().get("other"), Some(&Value::Null));
    assert_eq!(serde_yaml::from_str::<Value>("- &a\n- *a\n").unwrap(), Value::Sequence(vec![Value::Null, Value::Null]));
    assert_eq!(serde_yaml::from_str::<Value>("!!str").unwrap(), Value::String(String::new()));
    assert!(err_of("*a").to_string().contains("unknown anchor"));
    assert!(err_of("- *a\n- &a x\n").to_string().contains("unknown anchor"), "an alias before its anchor");
    // an anchor used again later names the newer node
    let value = serde_yaml::from_str::<Value>("- &a 1\n- *a\n- &a 2\n- *a\n").unwrap();
    assert_eq!(value, Value::Sequence([1u64, 1, 2, 2].map(|n| Value::Number(Number::from(n))).to_vec()));
    // markers with nothing after them: any answer, no panic
    for text in [
        "---",
        "...",
        "--- ---",
        "---\n---\n",
        "- ",
        "-",
        "?",
        "? a",
        ":",
        ": a",
        "!",
        "!!",
        "!<",
        "&",
        "*",
        "%YAML 1.2",
        "%TAG ! x",
        "%YAML 1.2\n---\na",
        "[",
        "]",
        "{",
        "}",
        ",",
        "[,]",
        "{,}",
        "[a,,b]",
        "|",
        ">",
        "|\n",
        "'",
        "\"",
        "\"\\",
        "\"\\u12",
        "a: |+\n",
        "a: >2\n",
    ] {
        let _ = serde_yaml::from_str::<Value>(text);
    }
}

// spec: BUILD-066
#[test]
fn build_066_hostile_tabs_crlf_and_the_byte_order_mark() {
    // a tab is not an indent
    assert!(serde_yaml::from_str::<Value>("a:\n\tb: 1\n").is_err());
    // but it separates
    let _ = serde_yaml::from_str::<Value>("a:\t1\n");

    // CRLF is read as LF is, also in block scalars
    let lf = serde_yaml::from_str::<Value>("a: 1\nb:\n  - x\n  - y\nt: |\n  one\n  two\n").unwrap();
    let crlf = serde_yaml::from_str::<Value>("a: 1\r\nb:\r\n  - x\r\n  - y\r\nt: |\r\n  one\r\n  two\r\n").unwrap();
    assert_eq!(lf, crlf);
    assert_eq!(crlf.get("t").and_then(Value::as_str), Some("one\ntwo\n"));
    // and a lone CR
    let _ = serde_yaml::from_str::<Value>("a: 1\rb: 2\r");

    // a byte order mark at the start is skipped, as text and as bytes
    assert_eq!(serde_yaml::from_str::<Value>("\u{feff}a: 1\n").unwrap().get("a"), Some(&Value::Number(Number::from(1u64))));
    assert_eq!(serde_yaml::from_slice::<Value>(b"\xEF\xBB\xBFa: 1\n").unwrap().get("a"), Some(&Value::Number(Number::from(1u64))));
    assert_eq!(serde_yaml::from_str::<Value>("\u{feff}").unwrap(), Value::Null);
    // inside the text: an error, or text, never a panic
    let _ = serde_yaml::from_str::<Value>("a: 1\n\u{feff}b: 2\n");
    let _ = serde_yaml::from_str::<Value>("a: x\u{feff}y\n");
    let _ = serde_yaml::from_str::<Value>("a: [\u{feff}]\n");
}

// spec: BUILD-066
#[test]
fn build_066_hostile_an_error_after_multibyte_text_names_a_character_boundary() {
    let texts = ["ünï: [1,\n", "k: 日本語\nb: [\n", "- é\n- ü\n- {a: ", "😀: 😀\n  x: 1\n", "a: 'é\n", "a: \"ü\\q\"\n", "é: 1\né: 2\n- x\n", "k: ünï: x\n"];
    for text in texts {
        match serde_yaml::from_str::<Value>(text) {
            Ok(_) => {}
            Err(err) => {
                let location = err.location().expect("a place");
                assert!(location.index() <= text.len(), "{text:?}: {err}");
                assert!(text.is_char_boundary(location.index()), "{text:?}: {err}");
                assert!(location.line() >= 1 && location.column() >= 1);
            }
        }
    }
}

// spec: BUILD-066
#[test]
fn build_066_hostile_a_hundred_thousand_entries_are_read_fast_enough() {
    let list = "- 1\n".repeat(300_000);
    assert_eq!(serde_yaml::from_str::<Vec<u32>>(&list).unwrap().len(), 300_000);
    let map: String = (0..100_000).map(|i| format!("k{i}: {i}\n")).collect();
    assert_eq!(serde_yaml::from_str::<Value>(&map).unwrap().as_mapping().map(|m| m.len()), Some(100_000));
    let flow = format!("[{}]", vec!["1"; 200_000].join(","));
    assert_eq!(serde_yaml::from_str::<Vec<u32>>(&flow).unwrap().len(), 200_000);
}
