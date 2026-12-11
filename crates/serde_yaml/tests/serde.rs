//! Writing and reading back: ported from `tests/test_serde.rs` of serde_yaml 0.9.34, (c) David Tolnay, MIT OR Apache-2.0 (see
//! LICENSE-MIT and LICENSE-APACHE), with its expected texts where this crate writes the same (it writes a string with a line
//! break double-quoted, a char as a string and does not fold long lines), then tests of the quoting rules and a property test:
//! what `to_string` writes, `from_str` reads back as the same value.

mod common;

use common::indoc;
use proptest::prelude::*;
use serde::de::DeserializeOwned;
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Number, Value};
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::iter;

fn test_serde<T>(thing: &T, yaml: &str)
where
    T: Serialize + DeserializeOwned + PartialEq + Debug,
{
    let serialized = serde_yaml::to_string(&thing).unwrap();
    assert_eq!(yaml, serialized);

    let deserialized: T = serde_yaml::from_str(yaml).unwrap();
    assert_eq!(*thing, deserialized);

    // through a Value the text is the same, unless it has tags (a Value has none)
    let value: Value = serde_yaml::from_str(yaml).unwrap();
    if !yaml.contains('!') {
        assert_eq!(yaml, serde_yaml::to_string(&value).unwrap(), "the same text through a Value");
    }

    serde_yaml::from_str::<serde::de::IgnoredAny>(yaml).unwrap();
}

// spec: BUILD-066
#[test]
fn build_066_serde_numbers() {
    test_serde(&256, "256\n");
    test_serde(&u64::MAX, "18446744073709551615\n");
    test_serde(&i64::MIN, "-9223372036854775808\n");
    test_serde(&i64::MAX, "9223372036854775807\n");
    test_serde(&-256i128, "-256\n");
    test_serde(&256u128, "256\n");
    assert_eq!(serde_yaml::to_string(&u128::MAX).unwrap(), "340282366920938463463374607431768211455\n");
    assert_eq!(serde_yaml::to_string(&i128::MIN).unwrap(), "-170141183460469231731687303715884105728\n");
}

// spec: BUILD-066
#[test]
fn build_066_serde_float() {
    test_serde(&25.6, "25.6\n");
    test_serde(&25.0, "25.0\n");
    test_serde(&f64::INFINITY, ".inf\n");
    test_serde(&f64::NEG_INFINITY, "-.inf\n");
    assert_eq!(serde_yaml::to_string(&f64::NAN).unwrap(), ".nan\n");
    assert!(serde_yaml::from_str::<f64>(".nan\n").unwrap().is_nan());
    // exponents and tiny numbers read back as floats, not as integers
    for f in [1e20, 1e300, 1.5e-7, f64::MAX, f64::MIN_POSITIVE, -0.0, 1e16, 123456789012345680.0] {
        let text = serde_yaml::to_string(&f).unwrap();
        assert_eq!(serde_yaml::from_str::<f64>(&text).unwrap().to_bits(), f.to_bits(), "{text}");
        assert!(matches!(serde_yaml::from_str::<Value>(&text).unwrap(), Value::Number(n) if n.as_u64().is_none() && n.as_i64().is_none()), "{text} is a float");
    }
}

// spec: BUILD-066
#[test]
fn build_066_serde_float32() {
    test_serde(&25.5f32, "25.5\n");
    test_serde(&f32::INFINITY, ".inf\n");
    test_serde(&f32::NEG_INFINITY, "-.inf\n");
    assert!(serde_yaml::from_str::<f32>(".nan\n").unwrap().is_nan());
    assert_eq!(serde_yaml::to_string(&0.1f32).unwrap(), "0.1\n");
}

// spec: BUILD-066
#[test]
fn build_066_serde_char_is_a_string() {
    for (ch, text) in [('.', ".\n"), ('#', "'#'\n"), ('-', "'-'\n"), ('1', "'1'\n"), ('\n', "\"\\n\"\n")] {
        assert_eq!(serde_yaml::to_string(&ch).unwrap(), text);
        assert_eq!(serde_yaml::from_str::<char>(text).unwrap(), ch);
    }
}

// spec: BUILD-066
#[test]
fn build_066_serde_vec_and_map() {
    test_serde(&vec![1, 2, 3], "- 1\n- 2\n- 3\n");
    let mut thing = BTreeMap::new();
    thing.insert("x".to_owned(), 1);
    thing.insert("y".to_owned(), 2);
    // the writer quotes a key that a YAML 1.1 reader takes for a boolean (`y`)
    test_serde(&thing, "x: 1\n'y': 2\n");
}

// spec: BUILD-066
#[test]
fn build_066_serde_map_key_value() {
    struct Map;

    impl serde::Serialize for Map {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: serde::Serializer,
        {
            // Test maps which do not serialize using serialize_entry.
            let mut map = serializer.serialize_map(Some(1))?;
            map.serialize_key("k")?;
            map.serialize_value("v")?;
            map.end()
        }
    }

    assert_eq!("k: v\n", serde_yaml::to_string(&Map).unwrap());
}

// spec: BUILD-066
#[test]
fn build_066_serde_basic_struct() {
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Basic {
        x: isize,
        y: String,
        z: bool,
    }
    let thing = Basic { x: -4, y: "hi\tquoted".to_owned(), z: true };
    let yaml = indoc(
        r#"
        x: -4
        'y': "hi\tquoted"
        z: true
    "#,
    );
    test_serde(&thing, &yaml);
}

// spec: BUILD-066
#[test]
fn build_066_serde_string_escapes() {
    test_serde(&"ascii".to_owned(), "ascii\n");

    let yaml = indoc(
        r#"
        "\0\a\b\t\n\v\f\r\e\"\\\N\L\P"
    "#,
    );
    test_serde(&"\0\u{7}\u{8}\t\n\u{b}\u{c}\r\u{1b}\"\\\u{85}\u{2028}\u{2029}".to_owned(), &yaml);

    let yaml = indoc(
        r#"
        "\x1F\uFEFF"
    "#,
    );
    test_serde(&"\u{1f}\u{feff}".to_owned(), &yaml);

    test_serde(&"\u{1f389}".to_owned(), "🎉\n");
}

// spec: BUILD-066
#[test]
fn build_066_serde_multiline_string() {
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Struct {
        trailing_newline: String,
        no_trailing_newline: String,
    }
    let thing = Struct { trailing_newline: "aaa\nbbb\n".to_owned(), no_trailing_newline: "aaa\nbbb".to_owned() };
    // serde_yaml writes these as literal blocks (`|` and `|-`); this crate writes them double-quoted, which every reader reads back
    let yaml = indoc(
        r#"
        trailing_newline: "aaa\nbbb\n"
        no_trailing_newline: "aaa\nbbb"
    "#,
    );
    test_serde(&thing, &yaml);
    // and a literal block from outside is read
    let read: Struct = serde_yaml::from_str("trailing_newline: |\n  aaa\n  bbb\nno_trailing_newline: |-\n  aaa\n  bbb\n").unwrap();
    assert_eq!(read, thing);
}

// spec: BUILD-066
#[test]
fn build_066_serde_strings_needing_quote() {
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Struct {
        boolean: String,
        integer: String,
        void: String,
        leading_zeros: String,
    }
    let thing = Struct { boolean: "true".to_owned(), integer: "1".to_owned(), void: "null".to_owned(), leading_zeros: "007".to_owned() };
    let yaml = indoc(
        "
        boolean: 'true'
        integer: '1'
        void: 'null'
        leading_zeros: '007'
    ",
    );
    test_serde(&thing, &yaml);
}

// spec: BUILD-066
#[test]
fn build_066_serde_nested_vec_and_struct() {
    let thing = vec![vec![1, 2, 3], vec![4, 5, 6]];
    test_serde(&thing, "- - 1\n  - 2\n  - 3\n- - 4\n  - 5\n  - 6\n");

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Outer {
        inner: Inner,
    }
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Inner {
        v: u16,
    }
    test_serde(&Outer { inner: Inner { v: 512 } }, "inner:\n  v: 512\n");
}

// spec: BUILD-066
#[test]
fn build_066_serde_enums() {
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    enum Outer {
        Inner(Inner),
    }
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    enum Inner {
        Unit,
    }
    test_serde(&Outer::Inner(Inner::Unit), "!Inner Unit\n");

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    enum Variant {
        First,
        Second,
        Size(usize),
        Rgb(u8, u8, u8),
        Color { r: u8, g: u8, b: u8 },
    }
    test_serde(&Variant::First, "First\n");
    test_serde(&Variant::Second, "Second\n");
    test_serde(&Variant::Size(127), "!Size 127\n");
    test_serde(&Variant::Rgb(32, 64, 96), "!Rgb\n- 32\n- 64\n- 96\n");
    test_serde(&Variant::Color { r: 32, g: 64, b: 96 }, "!Color\nr: 32\ng: 64\nb: 96\n");
    // in a sequence and in a map
    test_serde(&vec![Variant::Size(1), Variant::Rgb(1, 2, 3), Variant::Color { r: 1, g: 2, b: 3 }, Variant::First], "- !Size 1\n- !Rgb\n  - 1\n  - 2\n  - 3\n- !Color\n  r: 1\n  g: 2\n  b: 3\n- First\n");

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Bindings {
        profile: Profile,
    }
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    enum Profile {
        ClassValidator { class_name: String },
    }
    let thing = Bindings { profile: Profile::ClassValidator { class_name: "ApplicationConfig".to_owned() } };
    test_serde(&thing, "profile: !ClassValidator\n  class_name: ApplicationConfig\n");
}

// spec: BUILD-066
#[test]
fn build_066_serde_option_unit_and_newtype() {
    test_serde(&vec![Some(1), None, Some(3)], "- 1\n- null\n- 3\n");
    test_serde(&vec![(), ()], "- null\n- null\n");

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Foo;
    test_serde(&Foo, "null\n");

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct OriginalType {
        v: u16,
    }
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct NewType(OriginalType);
    test_serde(&NewType(OriginalType { v: 1 }), "v: 1\n");
}

// spec: BUILD-066
#[test]
fn build_066_serde_value() {
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    pub struct GenericInstructions {
        #[serde(rename = "type")]
        pub typ: String,
        pub config: Value,
    }
    let thing = GenericInstructions {
        typ: "primary".to_string(),
        config: Value::Sequence(vec![Value::Null, Value::Bool(true), Value::Number(Number::from(65535u64)), Value::Number(Number::from(0.54321)), Value::String("s".into()), Value::Mapping(Mapping::new())]),
    };
    let yaml = indoc(
        "
        type: primary
        config:
        - null
        - true
        - 65535
        - 0.54321
        - s
        - {}
    ",
    );
    test_serde(&thing, &yaml);
}

// spec: BUILD-066
#[test]
fn build_066_serde_long_string_is_not_folded() {
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Data {
        pub string: String,
    }
    let thing = Data { string: iter::repeat(["word", " "]).flatten().take(69).collect() };
    let yaml = format!("string: {}\n", iter::repeat_n("word", 35).collect::<Vec<_>>().join(" "));
    test_serde(&thing, &yaml);
}

// spec: BUILD-066
#[test]
fn build_066_serde_layout_of_nested_collections() {
    let mut inner = Mapping::new();
    inner.insert(Value::String("c".into()), Value::String("d".into()));
    let mut m = Mapping::new();
    m.insert(Value::String("a".into()), Value::Sequence(vec![Value::Number(Number::from(1u64)), Value::Number(Number::from(2u64))]));
    m.insert(Value::String("b".into()), Value::Mapping(inner.clone()));
    m.insert(Value::String("empty list".into()), Value::Sequence(vec![]));
    m.insert(Value::String("empty map".into()), Value::Mapping(Mapping::new()));
    let top = Value::Mapping(m);
    let text = "a:\n- 1\n- 2\nb:\n  c: d\nempty list: []\nempty map: {}\n";
    assert_eq!(serde_yaml::to_string(&top).unwrap(), text);
    assert_eq!(serde_yaml::from_str::<Value>(text).unwrap(), top);

    // maps and lists in lists
    let mut item = Mapping::new();
    item.insert(Value::String("k".into()), Value::Number(Number::from(1u64)));
    item.insert(Value::String("l".into()), Value::Sequence(vec![Value::Bool(true), Value::Sequence(vec![Value::Null])]));
    let list = Value::Sequence(vec![Value::Mapping(item), Value::Mapping(inner), Value::Sequence(vec![Value::String("x".into()), Value::Sequence(vec![])])]);
    let text = "- k: 1\n  l:\n  - true\n  - - null\n- c: d\n- - x\n  - []\n";
    assert_eq!(serde_yaml::to_string(&list).unwrap(), text);
    assert_eq!(serde_yaml::from_str::<Value>(text).unwrap(), list);
}

// spec: BUILD-066
#[test]
fn build_066_serde_strings_that_look_like_something_else_are_quoted() {
    let strings = [
        "",
        " ",
        "null",
        "Null",
        "NULL",
        "~",
        "true",
        "True",
        "FALSE",
        "yes",
        "No",
        "on",
        "OFF",
        "y",
        "N",
        "1",
        "-1",
        "+1",
        "007",
        "0x1F",
        "0o17",
        "0b101",
        "1.5",
        "1e3",
        ".5",
        ".inf",
        "-.inf",
        ".nan",
        "2026-12-08",
        "2026-12-08T10:00:00Z",
        "1_000",
        "12:30",
        "<<",
        "=",
        "a: b",
        "a #b",
        "#a",
        "&a",
        "*a",
        "!a",
        "|",
        ">",
        "- a",
        "-",
        "?",
        "? a",
        ":",
        ": a",
        "a:",
        "%a",
        "@a",
        "`a",
        "'a'",
        "\"a\"",
        "[a]",
        "{a}",
        ",",
        "a,b",
        "---",
        "--- a",
        "...",
        " lead",
        "trail ",
        "a\nb",
        "tab\there",
        "\u{7f}",
        "\u{80}",
        "\u{85}",
        "\u{a0}",
        "\u{2028}",
        "\u{feff}",
        "\u{fffe}",
        "é",
        "日本語",
        "😀",
        "a'b",
        "'",
        "\\",
        "a\\nb",
    ];
    for s in strings {
        let text = serde_yaml::to_string(&s).unwrap();
        assert_eq!(serde_yaml::from_str::<String>(&text).unwrap(), s, "{s:?} written as {text:?}");
        assert_eq!(serde_yaml::from_str::<Value>(&text).unwrap(), Value::String(s.to_string()), "{s:?} written as {text:?} is not a string value");
        // as a key and in a list as well
        let mut m = Mapping::new();
        m.insert(Value::String(s.to_string()), Value::Sequence(vec![Value::String(s.to_string())]));
        let value = Value::Mapping(m);
        let text = serde_yaml::to_string(&value).unwrap();
        assert_eq!(serde_yaml::from_str::<Value>(&text).unwrap(), value, "{s:?} as key and item, written as {text:?}");
    }
    // the ones that are plain stay plain
    for plain in ["hello", "a b", "a-b", "x.y", "path/to/file", "a#b", "a:b", "ünï", "2026", "v1.2.3", "a,b"] {
        let text = serde_yaml::to_string(&plain).unwrap();
        // "2026" is a number, the others are not: only the first is quoted
        assert_eq!(text.starts_with('\''), plain == "2026", "{plain:?} written as {text:?}");
    }
}

// spec: BUILD-066
#[test]
fn build_066_serde_what_cannot_be_written_is_an_error() {
    assert!(serde_yaml::to_string(&serde_bytes_like()).unwrap_err().to_string().contains("bytes"));
    // a key that is a sequence or a map
    let mut key = Mapping::new();
    key.insert(Value::String("k".into()), Value::Null);
    let mut m = Mapping::new();
    m.insert(Value::Mapping(key), Value::Null);
    assert!(serde_yaml::to_string(&Value::Mapping(m)).unwrap_err().to_string().contains("key"));
    // a key longer than a simple key may be
    let mut m = Mapping::new();
    m.insert(Value::String("k".repeat(2000)), Value::Null);
    assert!(serde_yaml::to_string(&Value::Mapping(m)).unwrap_err().to_string().contains("1024"));
    // nesting deeper than the reader takes
    let mut deep = Value::Null;
    for _ in 0..200 {
        deep = Value::Sequence(vec![deep]);
    }
    assert!(serde_yaml::to_string(&deep).unwrap_err().to_string().contains("recursion limit"));
    // the deepest that is read is written
    let mut ok = Value::Null;
    for _ in 0..128 {
        ok = Value::Sequence(vec![ok]);
    }
    let text = serde_yaml::to_string(&ok).unwrap();
    assert_eq!(serde_yaml::from_str::<Value>(&text).unwrap(), ok);
}

/// A value that serializes as bytes.
fn serde_bytes_like() -> impl Serialize {
    struct Bytes;
    impl Serialize for Bytes {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_bytes(&[1, 2, 3])
        }
    }
    Bytes
}

fn special_char() -> impl Strategy<Value = char> {
    prop_oneof![
        any::<char>(),
        prop::sample::select(vec![
            ' ', ' ', ':', '#', '-', '\'', '"', '\n', '\t', '\r', '\\', '0', '1', 'e', '.', '~', '!', '&', '*', '[', ']', '{', '}', ',', '?', '|', '>', '%', '@', '`', '\u{85}', '\u{a0}', '\u{feff}', '\u{2028}', '\u{fffe}', '\0', 'y', 'n',
            '<', '='
        ]),
    ]
}

fn arb_string() -> impl Strategy<Value = String> {
    prop::collection::vec(special_char(), 0..12).prop_map(String::from_iter)
}

fn arb_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<u64>().prop_map(|n| Value::Number(n.into())),
        any::<i64>().prop_map(|n| Value::Number(n.into())),
        any::<f64>().prop_filter("finite", |f| f.is_finite()).prop_map(|f| Value::Number(f.into())),
        prop_oneof![Just(f64::INFINITY), Just(f64::NEG_INFINITY)].prop_map(|f| Value::Number(f.into())),
        arb_string().prop_map(Value::String),
    ];
    leaf.prop_recursive(4, 48, 6, |inner| {
        let key = prop_oneof![arb_string().prop_map(Value::String), any::<i64>().prop_map(|n| Value::Number(n.into())), any::<bool>().prop_map(Value::Bool), Just(Value::Null)];
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Sequence),
            prop::collection::vec((key, inner), 0..6).prop_map(|entries| {
                let mut m = Mapping::new();
                for (k, v) in entries {
                    m.insert(k, v);
                }
                Value::Mapping(m)
            }),
        ]
    })
}

proptest! {
    // spec: BUILD-066
    #[test]
    fn build_066_serde_what_to_string_writes_from_str_reads_back(value in arb_value()) {
        let text = serde_yaml::to_string(&value).unwrap();
        let back: Value = serde_yaml::from_str(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        prop_assert_eq!(&back, &value, "written as\n{}", text);
        // and the text of what was read back is the same text
        prop_assert_eq!(serde_yaml::to_string(&back).unwrap(), text);
    }

    // spec: BUILD-066
    #[test]
    fn build_066_serde_a_string_of_any_characters_is_read_back(s in arb_string()) {
        let text = serde_yaml::to_string(&s).unwrap();
        prop_assert_eq!(serde_yaml::from_str::<String>(&text).unwrap(), s.clone(), "written as {:?}", text);
        let text = serde_yaml::to_string(&vec![s.clone()]).unwrap();
        prop_assert_eq!(serde_yaml::from_str::<Vec<String>>(&text).unwrap(), vec![s], "written as {:?}", text);
    }

    // spec: BUILD-066
    #[test]
    fn build_066_serde_any_bytes_are_read_or_refused_without_a_panic(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        let _ = serde_yaml::from_slice::<Value>(&bytes);
    }

    // spec: BUILD-066
    #[test]
    fn build_066_serde_any_text_of_yaml_characters_is_read_or_refused_without_a_panic(text in prop::collection::vec(prop::sample::select(vec!['a', '1', ' ', '\n', '\t', '-', ':', '?', '[', ']', '{', '}', ',', '&', '*', '!', '|', '>', '#', '\'', '"', '%', '@', '`', '~', '.', '\r', '\u{feff}', '\0', 'é']), 0..120).prop_map(String::from_iter)) {
        if let Ok(value) = serde_yaml::from_str::<Value>(&text) {
            // what is read can be written, and what is written is read back
            let written = serde_yaml::to_string(&value);
            if let Ok(written) = written {
                let back: Value = serde_yaml::from_str(&written).unwrap_or_else(|e| panic!("{e}\n{written}"));
                // (NaN is the one value that is not equal to itself)
                if !format!("{value:?}").contains("NaN") {
                    prop_assert_eq!(back, value);
                }
            }
        }
    }
}
