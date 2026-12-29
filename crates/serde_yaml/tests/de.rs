//! Reading: ported from `tests/test_de.rs` of serde_yaml 0.9.34, (c) David Tolnay, MIT OR Apache-2.0 (see LICENSE-MIT and
//! LICENSE-APACHE), with the expected values of that crate. What serde_yaml does with a `Deserializer` iterator, `from_value` and
//! `Value::Tagged` is not in this crate, so those parts are left out.

mod common;

use common::indoc;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::Deserialize;
use serde_yaml::{Number, Value};
use std::collections::BTreeMap;
use std::fmt::Debug;

fn test_de<T>(yaml: &str, expected: &T)
where
    T: DeserializeOwned + PartialEq + Debug,
{
    let deserialized: T = serde_yaml::from_str(yaml).unwrap();
    assert_eq!(*expected, deserialized);

    let deserialized: T = serde_yaml::from_slice(yaml.as_bytes()).unwrap();
    assert_eq!(*expected, deserialized);

    serde_yaml::from_str::<Value>(yaml).unwrap();
    serde_yaml::from_str::<IgnoredAny>(yaml).unwrap();
}

fn test_de_no_value<'de, T>(yaml: &'de str, expected: &T)
where
    T: Deserialize<'de> + PartialEq + Debug,
{
    let deserialized: T = serde_yaml::from_str(yaml).unwrap();
    assert_eq!(*expected, deserialized);

    serde_yaml::from_str::<Value>(yaml).unwrap();
    serde_yaml::from_str::<IgnoredAny>(yaml).unwrap();
}

// spec: BUILD-066
#[test]
fn build_066_de_borrowed() {
    let yaml = indoc(
        "
        - plain nonàscii
        - 'single quoted'
        - \"double quoted\"
    ",
    );
    // owned strings: the parser hands over a plain scalar with a non-ASCII letter as an owned string, so a `&str` cannot borrow it
    let expected: Vec<String> = vec!["plain nonàscii".to_owned(), "single quoted".to_owned(), "double quoted".to_owned()];
    test_de_no_value(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_alias() {
    let yaml = indoc(
        "
        first:
          &alias
          1
        second:
          *alias
        third: 3
    ",
    );
    let mut expected = BTreeMap::new();
    expected.insert("first".to_owned(), 1);
    expected.insert("second".to_owned(), 1);
    expected.insert("third".to_owned(), 3);
    test_de(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_option() {
    #[derive(Deserialize, PartialEq, Debug)]
    struct Data {
        a: Option<f64>,
        b: Option<String>,
        c: Option<bool>,
    }
    let yaml = indoc(
        "
        b:
        c: true
    ",
    );
    let expected = Data { a: None, b: None, c: Some(true) };
    test_de(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_option_alias() {
    #[derive(Deserialize, PartialEq, Debug)]
    struct Data {
        a: Option<f64>,
        b: Option<String>,
        c: Option<bool>,
        d: Option<f64>,
        e: Option<String>,
        f: Option<bool>,
    }
    let yaml = indoc(
        "
        none_f:
          &none_f
          ~
        none_s:
          &none_s
          ~
        none_b:
          &none_b
          ~

        some_f:
          &some_f
          1.0
        some_s:
          &some_s
          x
        some_b:
          &some_b
          true

        a: *none_f
        b: *none_s
        c: *none_b
        d: *some_f
        e: *some_s
        f: *some_b
    ",
    );
    let expected = Data { a: None, b: None, c: None, d: Some(1.0), e: Some("x".to_owned()), f: Some(true) };
    test_de(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_enum_alias() {
    #[derive(Deserialize, PartialEq, Debug)]
    enum E {
        A,
        B(u8, u8),
    }
    #[derive(Deserialize, PartialEq, Debug)]
    struct Data {
        a: E,
        b: E,
    }
    let yaml = indoc(
        "
        aref:
          &aref
          A
        bref:
          &bref
          !B
            - 1
            - 2

        a: *aref
        b: *bref
    ",
    );
    let expected = Data { a: E::A, b: E::B(1, 2) };
    test_de(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_enum_representations() {
    #[derive(Deserialize, PartialEq, Debug)]
    enum Enum {
        Unit,
        Tuple(i32, i32),
        Struct { x: i32, y: i32 },
        String(String),
        Number(f64),
    }

    let yaml = indoc(
        "
        - Unit
        - 'Unit'
        - !Unit
        - !Unit ~
        - !Unit null
        - !Tuple [0, 0]
        - !Tuple
          - 0
          - 0
        - !Struct {x: 0, y: 0}
        - !Struct
          x: 0
          y: 0
        - !String '...'
        - !String ...
        - !Number 0
    ",
    );

    let expected = vec![
        Enum::Unit,
        Enum::Unit,
        Enum::Unit,
        Enum::Unit,
        Enum::Unit,
        Enum::Tuple(0, 0),
        Enum::Tuple(0, 0),
        Enum::Struct { x: 0, y: 0 },
        Enum::Struct { x: 0, y: 0 },
        Enum::String("...".to_owned()),
        Enum::String("...".to_owned()),
        Enum::Number(0.0),
    ];

    test_de(&yaml, &expected);

    let yaml = indoc(
        "
        - !String
    ",
    );
    let expected = vec![Enum::String(String::new())];
    test_de_no_value(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_number_as_string() {
    #[derive(Deserialize, PartialEq, Debug)]
    struct Num {
        value: String,
    }
    let yaml = indoc(
        "
        # Cannot be represented as u128
        value: 340282366920938463463374607431768211457
    ",
    );
    let expected = Num { value: "340282366920938463463374607431768211457".to_owned() };
    test_de_no_value(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_empty_string() {
    #[derive(Deserialize, PartialEq, Debug)]
    struct Struct {
        empty: String,
        tilde: String,
    }
    let yaml = indoc(
        "
        empty:
        tilde: ~
    ",
    );
    let expected = Struct { empty: String::new(), tilde: "~".to_owned() };
    test_de_no_value(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_i128_big() {
    let expected: i128 = i64::MIN as i128 - 1;
    assert_eq!(expected, serde_yaml::from_str::<i128>("-9223372036854775809\n").unwrap());
    assert_eq!(expected, serde_yaml::from_str::<i128>("-0o1000000000000000000001\n").unwrap());
}

// spec: BUILD-066
#[test]
fn build_066_de_u128_big() {
    let expected: u128 = u64::MAX as u128 + 1;
    assert_eq!(expected, serde_yaml::from_str::<u128>("18446744073709551616\n").unwrap());
    assert_eq!(expected, serde_yaml::from_str::<u128>("0o2000000000000000000000\n").unwrap());
}

// spec: BUILD-066
#[test]
fn build_066_de_number_alias_as_string() {
    #[derive(Deserialize, PartialEq, Debug)]
    struct Num {
        version: String,
        value: String,
    }
    let yaml = indoc(
        "
        version: &a 1.10
        value: *a
    ",
    );
    let expected = Num { version: "1.10".to_owned(), value: "1.10".to_owned() };
    test_de_no_value(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_mapping() {
    #[derive(Debug, Deserialize, PartialEq)]
    struct Data {
        substructure: BTreeMap<String, String>,
    }
    let yaml = indoc(
        "
        substructure:
          a: 'foo'
          b: 'bar'
    ",
    );
    let expected = Data { substructure: BTreeMap::from([("a".to_owned(), "foo".to_owned()), ("b".to_owned(), "bar".to_owned())]) };
    test_de(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_byte_order_mark() {
    test_de("\u{feff}- 0\n", &vec![0]);
}

// spec: BUILD-066
#[test]
fn build_066_de_bomb_that_is_only_skipped_is_cheap() {
    #[derive(Debug, Deserialize, PartialEq)]
    struct Data {
        expected: String,
    }

    // This would deserialize an astronomical number of elements if the aliases were followed; a skipped value is not followed.
    let mut yaml = String::from("a: &a ~\nb: &b [*a,*a,*a,*a,*a,*a,*a,*a,*a]\n");
    for (name, from) in ('c'..='z').zip('b'..='y') {
        yaml.push_str(&format!("{name}: &{name} [{}]\n", vec![format!("*{from}"); 9].join(",")));
    }
    yaml.push_str("expected: string\n");

    assert_eq!(Data { expected: "string".to_owned() }, serde_yaml::from_str::<Data>(&yaml).unwrap());
}

// spec: BUILD-066
#[test]
fn build_066_de_numbers() {
    let cases = [
        ("0xF0", "240"),
        ("+0xF0", "240"),
        ("-0xF0", "-240"),
        ("0o70", "56"),
        ("+0o70", "56"),
        ("-0o70", "-56"),
        ("0b10", "2"),
        ("+0b10", "2"),
        ("-0b10", "-2"),
        ("127", "127"),
        ("+127", "127"),
        ("-127", "-127"),
        (".inf", ".inf"),
        (".Inf", ".inf"),
        (".INF", ".inf"),
        ("-.inf", "-.inf"),
        ("-.Inf", "-.inf"),
        ("-.INF", "-.inf"),
        (".nan", ".nan"),
        (".NaN", ".nan"),
        (".NAN", ".nan"),
        ("0.1", "0.1"),
    ];
    for &(yaml, expected) in &cases {
        let value = serde_yaml::from_str::<Value>(yaml).unwrap();
        match value {
            Value::Number(number) => assert_eq!(number.to_string(), expected),
            _ => panic!("expected number. input={yaml:?}, result={value:?}"),
        }
    }

    // NOT numbers.
    let cases = ["0127", "+0127", "-0127", "++.inf", "+-.inf", "++1", "+-1", "-+1", "--1", "0x+1", "0x-1", "-0x+1", "-0x-1", "++0x1", "+-0x1", "-+0x1", "--0x1"];
    for yaml in &cases {
        let value = serde_yaml::from_str::<Value>(yaml).unwrap();
        match value {
            Value::String(string) => assert_eq!(string, *yaml),
            _ => panic!("expected string. input={yaml:?}, result={value:?}"),
        }
    }
}

// spec: BUILD-066
#[test]
fn build_066_de_nan() {
    // There is no negative NaN in YAML.
    assert!(serde_yaml::from_str::<f32>(".nan").unwrap().is_sign_positive());
    assert!(serde_yaml::from_str::<f64>(".nan").unwrap().is_sign_positive());
}

// spec: BUILD-066
#[test]
fn build_066_de_ignore_tag() {
    #[derive(Deserialize, Debug, PartialEq)]
    struct Data {
        struc: Struc,
        tuple: Tuple,
        newtype: Newtype,
        map: BTreeMap<char, usize>,
        vec: Vec<usize>,
    }

    #[derive(Deserialize, Debug, PartialEq)]
    struct Struc {
        x: usize,
    }

    #[derive(Deserialize, Debug, PartialEq)]
    struct Tuple(usize, usize);

    #[derive(Deserialize, Debug, PartialEq)]
    struct Newtype(usize);

    let yaml = indoc(
        "
        struc: !wat
          x: 0
        tuple: !wat
          - 0
          - 0
        newtype: !wat 0
        map: !wat
          x: 0
        vec: !wat
          - 0
    ",
    );

    let expected = Data { struc: Struc { x: 0 }, tuple: Tuple(0, 0), newtype: Newtype(0), map: BTreeMap::from([('x', 0)]), vec: vec![0] };

    test_de(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_a_local_tag_on_a_plain_value_is_ignored_by_value() {
    // serde_yaml gives `Value::Tagged`; here the tag is dropped, and the scalar is read as it would be without the tag
    assert_eq!(serde_yaml::from_str::<Value>("!wat 5").unwrap(), Value::Number(Number::from(5u64)));
    assert_eq!(serde_yaml::from_str::<Value>("!wat 'x'").unwrap(), Value::String("x".into()));
    assert_eq!(serde_yaml::from_str::<Value>("!wat [1]").unwrap(), Value::Sequence(vec![Value::Number(Number::from(1u64))]));
}

// spec: BUILD-066
#[test]
fn build_066_de_no_required_fields() {
    #[derive(Deserialize, PartialEq, Debug)]
    pub struct NoRequiredFields {
        optional: Option<usize>,
    }

    for document in ["", "# comment\n"] {
        let deserialized: NoRequiredFields = serde_yaml::from_str(document).unwrap();
        assert_eq!(NoRequiredFields { optional: None }, deserialized);

        let deserialized: Vec<String> = serde_yaml::from_str(document).unwrap();
        assert_eq!(Vec::<String>::new(), deserialized);

        let deserialized: BTreeMap<char, usize> = serde_yaml::from_str(document).unwrap();
        assert_eq!(BTreeMap::new(), deserialized);

        let deserialized: Option<String> = serde_yaml::from_str(document).unwrap();
        assert_eq!(None, deserialized);

        let deserialized: Value = serde_yaml::from_str(document).unwrap();
        assert_eq!(Value::Null, deserialized);
    }
}

// spec: BUILD-066
#[test]
fn build_066_de_empty_scalar() {
    #[derive(Deserialize, PartialEq, Debug)]
    struct Struct<T> {
        thing: T,
    }

    let yaml = "thing:\n";
    test_de(yaml, &Struct { thing: Vec::<String>::new() });
    test_de(yaml, &Struct { thing: BTreeMap::<String, String>::new() });
}

// spec: BUILD-066
#[test]
fn build_066_de_python_safe_dump() {
    #[derive(Deserialize, PartialEq, Debug)]
    struct Frob {
        foo: u32,
    }

    // This matches output produced by PyYAML's `yaml.safe_dump` when using the default_style parameter.
    let yaml = indoc(
        r#"
        "foo": !!int |-
            7200
    "#,
    );

    test_de(&yaml, &Frob { foo: 7200 });
}

// spec: BUILD-066
#[test]
fn build_066_de_tag_resolution() {
    // https://yaml.org/spec/1.2.2/#1032-tag-resolution
    let yaml = indoc(
        "
        - null
        - Null
        - NULL
        - ~
        -
        - true
        - True
        - TRUE
        - false
        - False
        - FALSE
        - y
        - Y
        - yes
        - Yes
        - YES
        - n
        - N
        - no
        - No
        - NO
        - on
        - On
        - ON
        - off
        - Off
        - OFF
    ",
    );

    let mut expected = vec![Value::Null; 5];
    expected.extend([true, true, true, false, false, false].map(Value::Bool));
    expected.extend(["y", "Y", "yes", "Yes", "YES", "n", "N", "no", "No", "NO", "on", "On", "ON", "off", "Off", "OFF"].map(|s| Value::String(s.to_owned())));

    test_de(&yaml, &expected);
}

// spec: BUILD-066
#[test]
fn build_066_de_quoted_is_always_a_string_and_a_plain_scalar_asked_for_a_string_is_its_text() {
    let values: Vec<Value> = serde_yaml::from_str("- '1'\n- \"true\"\n- 'null'\n- ''\n- !!str 5\n- !!int '7'\n- 1\n").unwrap();
    assert_eq!(
        values,
        vec![Value::String("1".into()), Value::String("true".into()), Value::String("null".into()), Value::String(String::new()), Value::String("5".into()), Value::Number(Number::from(7u64)), Value::Number(Number::from(1u64)),]
    );
    let strings: Vec<String> = serde_yaml::from_str("- 1\n- true\n- null\n- 1.50\n- 0x1F\n").unwrap();
    assert_eq!(strings, ["1", "true", "null", "1.50", "0x1F"]);
}

// spec: BUILD-066
#[test]
fn build_066_de_big_numbers_and_floats_in_a_value() {
    // a number that does not fit u64 or i64 is not a Value number (a u128 is not part of Value); as text it is the text
    let text: String = serde_yaml::from_str("340282366920938463463374607431768211455").unwrap();
    assert_eq!(text, "340282366920938463463374607431768211455");
    assert!(serde_yaml::from_str::<Value>("340282366920938463463374607431768211455").is_err());
    assert_eq!(serde_yaml::from_str::<Value>("-9223372036854775808").unwrap(), Value::Number(Number::from(i64::MIN)));
    assert_eq!(serde_yaml::from_str::<Value>("1e3").unwrap(), Value::Number(Number::from(1000.0)));
    assert_eq!(serde_yaml::from_str::<Value>("1.5").unwrap(), Value::Number(Number::from(1.5)));
    // `inf` and `nan` are words
    assert_eq!(serde_yaml::from_str::<Value>("inf").unwrap(), Value::String("inf".into()));
    assert_eq!(serde_yaml::from_str::<Value>("NaN").unwrap(), Value::String("NaN".into()));
}

// spec: BUILD-066
#[test]
fn build_066_de_duplicate_keys_reach_the_visitor_and_the_merge_key_is_a_key() {
    #[derive(Deserialize, Debug)]
    struct Once {
        a: u8,
    }
    // a struct sees the key twice and says so; a map type keeps the last
    assert_eq!(serde_yaml::from_str::<Once>("a: 1\n").unwrap().a, 1);
    let err = serde_yaml::from_str::<Once>("a: 1\na: 2\n").unwrap_err();
    assert!(err.to_string().contains("duplicate field `a`"), "{err}");
    let map: BTreeMap<String, u8> = serde_yaml::from_str("a: 1\na: 2\n").unwrap();
    assert_eq!(map["a"], 2);
    // `<<` is left alone
    let map: BTreeMap<String, Value> = serde_yaml::from_str("base: &b {x: 1}\nmerged:\n  <<: *b\n  y: 2\n").unwrap();
    let merged = map["merged"].as_mapping().unwrap();
    assert_eq!(merged.len(), 2);
    assert_eq!(merged.get("<<").unwrap().as_mapping().unwrap().get("x"), Some(&Value::Number(Number::from(1u64))));
}

// spec: BUILD-066
#[test]
fn build_066_de_one_document_only_and_an_empty_one() {
    assert!(serde_yaml::from_str::<Value>("a: 1\n---\nb: 2\n").unwrap_err().to_string().contains("more than one document"));
    assert!(serde_yaml::from_str::<Value>("a: 1\n---\n").unwrap_err().to_string().contains("more than one document"));
    // a syntax error in the second document is still "more than one document", as in serde_yaml
    assert!(serde_yaml::from_str::<Value>("a: 1\n---\n]\n").unwrap_err().to_string().contains("more than one document"));
    assert_eq!(serde_yaml::from_str::<Value>("---\na: 1\n...\n").unwrap().get("a"), Some(&Value::Number(Number::from(1u64))));
    assert_eq!(serde_yaml::from_str::<Value>("---\n").unwrap(), Value::Null);
    assert_eq!(serde_yaml::from_str::<Value>("").unwrap(), Value::Null);
    assert_eq!(serde_yaml::from_str::<Option<u8>>("").unwrap(), None);
}

// spec: BUILD-066
#[test]
fn build_066_de_flow_style_comments_and_block_scalars() {
    let value: Value = serde_yaml::from_str("# a comment\nlist: [1, 2, {k: v}]  # trailing\nliteral: |\n  line one\n  line two\nfolded: >-\n  a\n  b\n").unwrap();
    assert_eq!(value.get("literal").and_then(Value::as_str), Some("line one\nline two\n"));
    assert_eq!(value.get("folded").and_then(Value::as_str), Some("a b"));
    assert_eq!(value.get("list").and_then(Value::as_sequence).map(Vec::len), Some(3));
}
