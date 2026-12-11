//! Errors: ported from `tests/test_error.rs` of serde_yaml 0.9.34, (c) David Tolnay, MIT OR Apache-2.0 (see LICENSE-MIT and
//! LICENSE-APACHE). The messages of serde (type, length, field) and the places are the ones of that crate; the messages of the
//! parser are saphyr-parser's, so those tests check the place and a part of the text.

mod common;

use common::indoc;
use serde::de::{SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::fmt::{self, Debug};

fn test_error<'de, T>(yaml: &'de str, expected: &str)
where
    T: Deserialize<'de> + Debug,
{
    let result = serde_yaml::from_str::<T>(yaml);
    assert_eq!(expected, result.unwrap_err().to_string());
}

// spec: BUILD-066
#[test]
fn build_066_error_scan_error_has_a_place() {
    let err = serde_yaml::from_str::<Value>("@invalid_yaml").unwrap_err();
    let location = err.location().expect("the place of the error");
    assert_eq!((location.line(), location.column(), location.index()), (1, 1, 0), "{err}");
    let err = serde_yaml::from_str::<Value>("a: 1\nb: [1, 2\n").unwrap_err();
    assert!(err.location().is_some_and(|l| l.line() >= 2), "{err}");
}

// spec: BUILD-066
#[test]
fn build_066_error_incorrect_type() {
    let yaml = indoc(
        "
        ---
        str
    ",
    );
    test_error::<i16>(&yaml, "invalid type: string \"str\", expected i16 at line 2 column 1");
}

// spec: BUILD-066
#[test]
fn build_066_error_incorrect_nested_type() {
    #[derive(Deserialize, Debug)]
    pub struct A {
        pub b: Vec<B>,
    }
    #[derive(Deserialize, Debug)]
    pub enum B {
        C(C),
    }
    #[derive(Deserialize, Debug)]
    pub struct C {
        pub d: bool,
    }
    let ok: A = serde_yaml::from_str("b:\n  - !C\n    d: true\n").unwrap();
    let B::C(c) = &ok.b[0];
    assert!(c.d);
    let yaml = indoc(
        "
        b:
          - !C
            d: fase
    ",
    );
    test_error::<A>(&yaml, "b[0].d: invalid type: string \"fase\", expected a boolean at line 3 column 8");
}

// spec: BUILD-066
#[test]
fn build_066_error_empty() {
    test_error::<String>("", "EOF while parsing a value");
}

// spec: BUILD-066
#[test]
fn build_066_error_missing_field() {
    #[derive(Deserialize, Debug)]
    pub struct Basic {
        pub v: bool,
        pub w: bool,
    }
    let ok: Basic = serde_yaml::from_str("v: true\nw: false\n").unwrap();
    assert!(ok.v && !ok.w);
    let yaml = indoc(
        "
        ---
        v: true
    ",
    );
    test_error::<Basic>(&yaml, "missing field `w` at line 2 column 1");
}

// spec: BUILD-066
#[test]
fn build_066_error_unknown_anchor() {
    let err = serde_yaml::from_str::<String>("---\n*some\n").unwrap_err();
    assert!(err.to_string().contains("unknown anchor"), "{err}");
    let location = err.location().unwrap();
    assert_eq!((location.line(), location.column()), (2, 1));
}

// spec: BUILD-066
#[test]
fn build_066_error_ignored_unknown_anchor() {
    #[derive(Deserialize, Debug)]
    pub struct Wrapper {
        pub c: (),
    }
    let Wrapper { c } = serde_yaml::from_str::<Wrapper>("c: ~\n").unwrap();
    let () = c;
    let err = serde_yaml::from_str::<Wrapper>("b: [*a]\nc: ~\n").unwrap_err();
    assert!(err.to_string().contains("unknown anchor"), "{err}");
    let location = err.location().unwrap();
    assert_eq!((location.line(), location.column()), (1, 5));
}

// spec: BUILD-066
#[test]
fn build_066_error_bytes() {
    test_error::<&[u8]>("...", "serialization and deserialization of bytes in YAML is not implemented");
}

// spec: BUILD-066
#[test]
fn build_066_error_two_documents() {
    let yaml = indoc(
        "
        ---
        0
        ---
        1
    ",
    );
    test_error::<usize>(&yaml, "deserializing from YAML containing more than one document is not supported");
}

// spec: BUILD-066
#[test]
fn build_066_error_second_document_syntax_error_is_more_than_one_document() {
    test_error::<usize>("---\n0\n---\n]\n", "deserializing from YAML containing more than one document is not supported");
}

// spec: BUILD-066
#[test]
fn build_066_error_missing_enum_tag() {
    #[derive(Deserialize, Debug)]
    pub enum E {
        V(usize),
    }
    // the payload is only ever read by the deserializer: name it here so it is not dead code
    let _read = |e: &E| match e {
        E::V(n) => *n,
    };
    let yaml = indoc(
        r#"
        "V": 16
        "other": 32
    "#,
    );
    test_error::<E>(&yaml, "invalid type: map, expected a YAML tag starting with '!'");
}

// spec: BUILD-066
#[test]
fn build_066_error_serialize_nested_enum() {
    #[derive(Serialize, Debug)]
    pub enum Outer {
        Inner(Inner),
    }
    #[derive(Serialize, Debug)]
    pub enum Inner {
        Newtype(usize),
        Tuple(usize, usize),
        Struct { x: usize },
    }

    let expected = "serializing nested enums in YAML is not supported yet";
    for e in [Outer::Inner(Inner::Newtype(0)), Outer::Inner(Inner::Tuple(0, 0)), Outer::Inner(Inner::Struct { x: 0 })] {
        assert_eq!(serde_yaml::to_string(&e).unwrap_err().to_string(), expected);
    }
}

// spec: BUILD-066
#[test]
fn build_066_error_deserialize_nested_enum() {
    #[derive(Deserialize, Debug)]
    pub enum Outer {
        Inner(Inner),
    }
    #[derive(Deserialize, Debug)]
    pub enum Inner {
        Variant(Vec<usize>),
    }
    // the payloads are only ever read by the deserializer: name them here so they are not dead code
    let _read = |o: &Outer| match o {
        Outer::Inner(Inner::Variant(v)) => v.len(),
    };

    let nested = "deserializing nested enum in Outer::Inner from YAML is not supported yet at line 2 column 1";
    test_error::<Outer>("---\n!Inner []\n", nested);
    test_error::<Outer>("---\n!Variant []\n", "unknown variant `Variant`, expected `Inner` at line 2 column 1");
    // two tags on one node: the parser refuses it before the enum is looked at (libyaml let it through)
    test_error::<Outer>("---\n!Inner !Variant []\n", "did not find expected <document start> at line 2 column 8");
}

// spec: BUILD-066
#[test]
fn build_066_error_variant_not_a_seq() {
    #[derive(Deserialize, Debug)]
    pub enum E {
        V(usize),
    }
    let E::V(five) = serde_yaml::from_str::<E>("!V 5\n").unwrap();
    assert_eq!(five, 5);
    test_error::<E>("---\n!V\nvalue: 0\n", "invalid type: map, expected usize at line 2 column 1");
}

// spec: BUILD-066
#[test]
fn build_066_error_struct_from_sequence() {
    #[derive(Deserialize, Debug)]
    pub struct Struct {
        pub x: usize,
        pub y: usize,
    }
    let ok: Struct = serde_yaml::from_str("x: 1\ny: 2\n").unwrap();
    assert_eq!(ok.x + ok.y, 3);
    test_error::<Struct>("[0, 0]\n", "invalid type: sequence, expected struct Struct");
}

// spec: BUILD-066
#[test]
fn build_066_error_bad_bool_int_float_null() {
    test_error::<bool>("---\n!!bool str\n", "invalid value: string \"str\", expected a boolean at line 2 column 1");
    test_error::<i64>("---\n!!int str\n", "invalid value: string \"str\", expected an integer at line 2 column 1");
    test_error::<f64>("---\n!!float str\n", "invalid value: string \"str\", expected a float at line 2 column 1");
    test_error::<()>("---\n!!null str\n", "invalid value: string \"str\", expected null at line 2 column 1");
}

// spec: BUILD-066
#[test]
fn build_066_error_tuple_lengths() {
    test_error::<(u8, u8, u8)>("---\n[0, 0]\n", "invalid length 2, expected a tuple of size 3 at line 2 column 1");
    test_error::<(u8, u8)>("---\n[0, 0, 0]\n", "invalid length 3, expected sequence of 2 elements at line 2 column 1");
}

// spec: BUILD-066
#[test]
fn build_066_error_invalid_scalar_type() {
    #[derive(Deserialize, Debug)]
    pub struct S {
        pub x: [i32; 1],
    }
    assert_eq!(serde_yaml::from_str::<S>("x: [3]\n").unwrap().x, [3]);
    test_error::<S>("x: ''\n", "x: invalid type: string \"\", expected an array of length 1 at line 1 column 4");
}

// spec: BUILD-066
#[test]
fn build_066_error_an_alias_inside_what_it_names_is_an_error() {
    #[derive(Deserialize, Debug)]
    pub struct S {
        pub x: Option<Box<S>>,
    }
    assert!(serde_yaml::from_str::<S>("x:\n").unwrap().x.is_none());
    // serde_yaml reads these until its recursion limit; here the text is refused at the alias
    for yaml in ["&a {'x': *a}", "&a [0, *a]", "&a [*a]", "- &a\n  - *a\n", "&a\nk: *a\n"] {
        let err = serde_yaml::from_str::<Value>(yaml).unwrap_err();
        assert!(err.to_string().contains("alias"), "{yaml:?}: {err}");
        assert!(err.location().is_some(), "{yaml:?}: {err}");
    }
    // an alias to a collection that is finished is fine, also in itself nested
    assert!(serde_yaml::from_str::<Value>("a: &a [1]\nb: &b [*a, *a]\nc: [*b]\n").is_ok());
}

// spec: BUILD-066
#[test]
fn build_066_error_finite_recursion_objects() {
    #[derive(Deserialize, Debug)]
    pub struct S {
        pub x: Option<Box<S>>,
    }
    assert!(serde_yaml::from_str::<S>("{'x': {'x': ~}}").unwrap().x.is_some());
    let yaml = "{'x':".repeat(1_000) + &"}".repeat(1_000);
    test_error::<S>(&yaml, "recursion limit exceeded at line 1 column 1276");
}

// spec: BUILD-066
#[test]
fn build_066_error_finite_recursion_arrays() {
    #[derive(Deserialize, Debug)]
    pub struct S(pub usize, pub Option<Box<S>>);
    assert_eq!(serde_yaml::from_str::<S>("[0, [1, ~]]").unwrap().1.unwrap().0, 1);
    let yaml = "[0, ".repeat(1_000) + &"]".repeat(1_000);
    test_error::<S>(&yaml, "recursion limit exceeded at line 1 column 1021");
}

// spec: BUILD-066
#[test]
fn build_066_error_billion_laughs_hits_the_repetition_limit() {
    #[derive(Debug)]
    struct X;

    impl<'de> Visitor<'de> for X {
        type Value = X;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("exponential blowup")
        }

        fn visit_unit<E>(self) -> Result<X, E> {
            Ok(X)
        }

        fn visit_seq<S>(self, mut seq: S) -> Result<X, S::Error>
        where
            S: SeqAccess<'de>,
        {
            while let Some(X) = seq.next_element()? {}
            Ok(X)
        }
    }

    impl<'de> Deserialize<'de> for X {
        fn deserialize<D>(deserializer: D) -> Result<X, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            deserializer.deserialize_any(X)
        }
    }

    let yaml = indoc(
        "
        a: &a ~
        b: &b [*a,*a,*a,*a,*a,*a,*a,*a,*a]
        c: &c [*b,*b,*b,*b,*b,*b,*b,*b,*b]
        d: &d [*c,*c,*c,*c,*c,*c,*c,*c,*c]
        e: &e [*d,*d,*d,*d,*d,*d,*d,*d,*d]
        f: &f [*e,*e,*e,*e,*e,*e,*e,*e,*e]
        g: &g [*f,*f,*f,*f,*f,*f,*f,*f,*f]
        h: &h [*g,*g,*g,*g,*g,*g,*g,*g,*g]
        i: &i [*h,*h,*h,*h,*h,*h,*h,*h,*h]
    ",
    );
    test_error::<BTreeMap<String, X>>(&yaml, "repetition limit exceeded");
    // the short chain is fine
    assert!(serde_yaml::from_str::<BTreeMap<String, X>>("a: &a ~\nb: &b [*a,*a]\nc: [*b,*b]\n").is_ok());
}

// spec: BUILD-066
#[test]
fn build_066_error_duplicate_keys_in_a_value() {
    let cases = [
        ("---\nthing: true\nthing: false\n", "duplicate entry with key \"thing\" at line 2 column 1"),
        ("---\nnull: true\n~: false\n", "duplicate entry with null key at line 2 column 1"),
        ("---\n99: true\n99: false\n", "duplicate entry with key 99 at line 2 column 1"),
        ("---\n{}: true\n{}: false\n", "duplicate entry in YAML map at line 2 column 1"),
    ];
    for (yaml, expected) in cases {
        test_error::<Value>(yaml, expected);
    }
}

// spec: BUILD-066
#[test]
fn build_066_error_the_place_is_in_bytes_and_characters() {
    // the index is a byte index, the column counts characters (typst takes the index as a byte range of the text)
    let text = "- ééé\n- k: 1\n";
    let err = serde_yaml::from_str::<Vec<String>>(text).unwrap_err();
    let location = err.location().unwrap();
    assert_eq!((location.line(), location.column()), (2, 3), "{err}");
    assert_eq!(location.index(), "- ééé\n- ".len());
    assert!(text.is_char_boundary(location.index()));
}
