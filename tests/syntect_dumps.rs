//! The vendored `syntect` (vendor/syntect-5.3.0) reads and writes its dumps with a module of its own instead of `bincode`
//! (BUILD-063, #267, RUSTSEC-2025-0141) and reads `.sublime-syntax` files with `yaml-rust2` instead of `yaml-rust` (#850,
//! RUSTSEC-2024-0320). The dumps of `two-face` were written by `bincode` 1.3, so what these tests pin is that the same bytes
//! come out and go in: every embedded syntax and theme of both `two-face` versions in the tree (0.5.2 is Shale's, 0.4.5 is
//! the one `typst-library` reads) loads and parses a line, fixed byte strings for every kind of value, a round trip, a
//! `.sublime-syntax` text that highlights, and dumps that are cut short, flipped, or lie about their lengths are an error and
//! not a panic or an allocation of the length they claim. A comparison with the real `bincode` 1.3.3 is not part of the tests
//! (the crate is out of the tree); it was made once with a throwaway program.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Debug;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use syntect::dumps::{dump_binary, dump_to_uncompressed_file, from_binary, from_reader, from_uncompressed_data, ErrorKind};
use syntect::highlighting::ThemeSet;
use syntect::parsing::{ParseState, ScopeStack, SyntaxDefinition, SyntaxSet, SyntaxSetBuilder};
use test_dir::TestDir;

// ---- the embedded sets of two-face ----

/// Parses one line with every syntax of `set`: each syntax's contexts are decoded on the way (they are zlib-compressed
/// dumps of their own), so a reader that is wrong anywhere fails here.
fn parse_a_line_with_every_syntax(set: &SyntaxSet, newlines: bool) {
    assert!(set.syntaxes().len() > 50, "only {} syntaxes", set.syntaxes().len());
    let line = if newlines { "let x = \"a\" + 1; // c\n" } else { "let x = \"a\" + 1; // c" };
    for syntax in set.syntaxes() {
        let mut state = ParseState::new(syntax);
        if let Err(e) = state.parse_line(line, set) {
            panic!("the syntax {:?} cannot parse a line: {e}", syntax.name);
        }
    }
}

#[test]
fn build_063_every_syntax_of_two_face_0_5_with_newlines_loads_and_parses_a_line() {
    parse_a_line_with_every_syntax(&two_face::syntax::extra_newlines(), true);
}

#[test]
fn build_063_every_syntax_of_two_face_0_5_without_newlines_loads_and_parses_a_line() {
    parse_a_line_with_every_syntax(&two_face::syntax::extra_no_newlines(), false);
}

#[test]
fn build_063_every_syntax_of_two_face_0_4_with_newlines_loads_and_parses_a_line() {
    parse_a_line_with_every_syntax(&two_face_04::syntax::extra_newlines(), true);
}

#[test]
fn build_063_every_syntax_of_two_face_0_4_without_newlines_loads_and_parses_a_line() {
    parse_a_line_with_every_syntax(&two_face_04::syntax::extra_no_newlines(), false);
}

#[test]
fn build_063_every_theme_of_both_two_face_versions_loads() {
    // every theme is a dump of its own inside the set, decoded here
    let all = ThemeSet::from(two_face::theme::extra());
    assert!(all.themes.len() > 10, "only {} themes", all.themes.len());
    assert!(all.themes.contains_key("Nord"));
    let all_04 = ThemeSet::from(two_face_04::theme::extra());
    assert!(all_04.themes.len() > 10, "only {} themes", all_04.themes.len());
    assert!(all_04.themes.contains_key("Nord"));
}

#[test]
fn build_063_the_compressed_acknowledgements_of_two_face_load() {
    assert!(!two_face::acknowledgement::listing().for_syntaxes().is_empty());
    assert!(!two_face_04::acknowledgement::listing().for_syntaxes().is_empty());
}

// ---- a `.sublime-syntax` text, and a dump of what it builds ----

const TINY: &str = r#"%YAML 1.2
---
name: Tiny
file_extensions: [tiny]
scope: source.tiny
contexts:
  main:
    - match: '\b(?:let|fn)\b'
      scope: keyword.control.tiny
    - match: '"'
      scope: punctuation.definition.string.begin.tiny
      push: string
    - match: '\d+'
      scope: constant.numeric.tiny
  string:
    - meta_scope: string.quoted.double.tiny
    - match: '"'
      scope: punctuation.definition.string.end.tiny
      pop: true
"#;

fn tiny_set() -> SyntaxSet {
    let syntax = SyntaxDefinition::load_from_str(TINY, true, None).expect("the tiny syntax is valid");
    let mut builder = SyntaxSetBuilder::new();
    builder.add(syntax);
    builder.build()
}

/// The scope stack in effect at each byte of an ASCII `line`, as text.
fn stacks(set: &SyntaxSet, line: &str) -> Vec<String> {
    let syntax = set.find_syntax_by_extension("tiny").expect("the tiny syntax is in the set");
    let mut state = ParseState::new(syntax);
    let ops = state.parse_line(line, set).expect("a line parses");
    let mut stack = ScopeStack::new();
    let mut result = Vec::new();
    let mut next = 0;
    for at in 0..line.len() {
        while next < ops.len() && ops[next].0 <= at {
            stack.apply(&ops[next].1).expect("an operation applies");
            next += 1;
        }
        // the text of a stack ends with a space
        result.push(stack.to_string().trim_end().to_owned());
    }
    result
}

const LINE: &str = "let x = \"a\" 12\n";

fn assert_tiny_highlights(set: &SyntaxSet) {
    let stacks = stacks(set, LINE);
    // let x = "a" 12
    // 0123456789...
    for (at, stack) in stacks.iter().enumerate().take(3) {
        assert!(stack.contains("keyword.control.tiny"), "byte {at}: {stack}");
    }
    assert_eq!(stacks[3], "source.tiny", "the space after `let`");
    assert_eq!(stacks[4], "source.tiny", "the `x`");
    assert!(stacks[8].contains("punctuation.definition.string.begin.tiny"), "the opening quote: {}", stacks[8]);
    assert!(stacks[9].contains("string.quoted.double.tiny") && !stacks[9].contains("punctuation"), "inside the string: {}", stacks[9]);
    assert!(stacks[10].contains("punctuation.definition.string.end.tiny"), "the closing quote: {}", stacks[10]);
    assert_eq!(stacks[11], "source.tiny", "the space after the string");
    for (at, stack) in stacks.iter().enumerate().skip(12).take(2) {
        assert!(stack.contains("constant.numeric.tiny"), "byte {at}: {stack}");
    }
}

#[test]
fn build_063_a_syntax_from_yaml_text_highlights() {
    assert_tiny_highlights(&tiny_set());
}

#[test]
fn build_063_a_bad_yaml_text_is_an_error_with_a_position() {
    let err = SyntaxDefinition::load_from_str("name: [unclosed\ncontexts: {", true, None).expect_err("not YAML");
    assert!(matches!(err, syntect::parsing::ParseSyntaxError::InvalidYaml(_)), "{err}");
    let err = SyntaxDefinition::load_from_str("name: Tiny\nscope: source.tiny\n", true, None).expect_err("no contexts");
    assert!(matches!(err, syntect::parsing::ParseSyntaxError::MissingMandatoryKey("contexts")), "{err}");
}

#[test]
fn build_063_a_built_set_survives_a_dump_and_a_load() {
    let set = tiny_set();
    let bytes = dump_binary(&set);
    let back: SyntaxSet = from_binary(&bytes);
    assert_eq!(back.syntaxes().len(), set.syntaxes().len());
    assert_tiny_highlights(&back);
    // reading the contexts did not change what is written
    assert_eq!(dump_binary(&back), bytes);
}

// ---- the bytes of every kind of value ----

/// The bytes that `value` is written as, without compression.
fn raw<T: Serialize>(value: &T) -> Vec<u8> {
    let dir = TestDir::new("syntect-dumps");
    let path = dir.path().join("dump.bin");
    dump_to_uncompressed_file(value, &path).expect("the dump is written");
    std::fs::read(&path).expect("the dump is read")
}

/// `value` is written as `bytes` and `bytes` are read as `value`.
#[track_caller]
fn pinned<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: T, bytes: &[u8]) {
    assert_eq!(raw(&value), bytes, "writing {value:?}");
    let back: T = from_uncompressed_data(bytes).expect("the bytes are read");
    assert_eq!(back, value, "reading {bytes:?}");
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Unit;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Newtype(u32);

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Pair {
    a: u8,
    b: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Kind {
    Nothing,
    One(u16),
    Two(u8, u8),
    Named { flag: bool, count: u8 },
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
enum Nest {
    Leaf,
    Deeper(Box<Nest>),
}

#[test]
fn build_063_integers_have_their_full_width_little_endian() {
    pinned(7u8, &[7]);
    pinned(-2i8, &[0xFE]);
    pinned(0x0102u16, &[2, 1]);
    pinned(-2i16, &[0xFE, 0xFF]);
    pinned(0x0102_0304u32, &[4, 3, 2, 1]);
    pinned(-1i32, &[0xFF; 4]);
    pinned(0x0102_0304_0506_0708u64, &[8, 7, 6, 5, 4, 3, 2, 1]);
    pinned(-2i64, &[0xFE, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    let mut one = [0u8; 16];
    one[0] = 1;
    pinned(1u128, &one);
    pinned(-1i128, &[0xFF; 16]);
    // usize and isize are 64 bits wide on every system
    pinned(5usize, &[5, 0, 0, 0, 0, 0, 0, 0]);
    pinned(-3isize, &[0xFD, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
}

#[test]
fn build_063_floats_are_their_bits_little_endian() {
    pinned(1.0f32, &[0, 0, 0x80, 0x3F]);
    pinned(1.0f64, &[0, 0, 0, 0, 0, 0, 0xF0, 0x3F]);
    pinned(-2.0f64, &[0, 0, 0, 0, 0, 0, 0, 0xC0]);
}

#[test]
fn build_063_bool_option_and_unit_are_a_byte_a_tag_and_nothing() {
    pinned(true, &[1]);
    pinned(false, &[0]);
    pinned(None::<u8>, &[0]);
    pinned(Some(9u8), &[1, 9]);
    pinned(Some(Some(1u8)), &[1, 1, 1]);
    pinned((), &[]);
    pinned(Unit, &[]);
}

#[test]
fn build_063_a_char_is_its_utf8() {
    pinned('a', &[0x61]);
    pinned('\u{e9}', &[0xC3, 0xA9]);
    pinned('\u{20ac}', &[0xE2, 0x82, 0xAC]);
    pinned('\u{1f600}', &[0xF0, 0x9F, 0x98, 0x80]);
}

#[test]
fn build_063_strings_and_sequences_have_a_u64_length_in_front() {
    pinned(String::new(), &[0; 8]);
    pinned("hi".to_owned(), &[2, 0, 0, 0, 0, 0, 0, 0, b'h', b'i']);
    pinned("\u{e9}".to_owned(), &[2, 0, 0, 0, 0, 0, 0, 0, 0xC3, 0xA9]);
    pinned(vec![1u16, 2], &[2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2, 0]);
    pinned(Vec::<u8>::new(), &[0; 8]);
    pinned(vec![Some('x'), None], &[2, 0, 0, 0, 0, 0, 0, 0, 1, b'x', 0]);
    // an array, a tuple and a structure have no length: their elements follow one by one
    pinned([1u8, 2, 3], &[1, 2, 3]);
    pinned((1u8, 2u16), &[1, 2, 0]);
    pinned(Newtype(0x0102_0304), &[4, 3, 2, 1]);
    pinned(Pair { a: 1, b: "z".to_owned() }, &[1, 1, 0, 0, 0, 0, 0, 0, 0, b'z']);
}

#[test]
fn build_063_maps_have_a_u64_count_of_pairs_in_front() {
    let mut ordered = BTreeMap::new();
    ordered.insert(1u8, 2u8);
    ordered.insert(3, 4);
    pinned(ordered, &[2, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4]);
    let mut one = HashMap::new();
    one.insert("k".to_owned(), 5u8);
    pinned(one, &[1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, b'k', 5]);
}

#[test]
fn build_063_an_enum_is_its_u32_variant_index_and_its_fields() {
    pinned(Kind::Nothing, &[0, 0, 0, 0]);
    pinned(Kind::One(0x0102), &[1, 0, 0, 0, 2, 1]);
    pinned(Kind::Two(3, 4), &[2, 0, 0, 0, 3, 4]);
    pinned(Kind::Named { flag: true, count: 5 }, &[3, 0, 0, 0, 1, 5]);
    pinned(Nest::Deeper(Box::new(Nest::Leaf)), &[1, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn build_063_bytes_after_the_value_are_not_an_error() {
    let value: u8 = from_uncompressed_data(&[7, 8, 9]).expect("trailing bytes are allowed");
    assert_eq!(value, 7);
}

// ---- broken dumps ----

fn kind_of<T: Debug>(result: Result<T, Box<ErrorKind>>) -> ErrorKind {
    *result.expect_err("the dump is broken")
}

#[test]
fn build_063_a_broken_value_is_an_error_that_says_what() {
    assert!(matches!(kind_of(from_uncompressed_data::<bool>(&[2])), ErrorKind::InvalidBoolEncoding(2)));
    assert!(matches!(kind_of(from_uncompressed_data::<Option<u8>>(&[2, 0])), ErrorKind::InvalidTagEncoding(2)));
    assert!(matches!(kind_of(from_uncompressed_data::<char>(&[0x80])), ErrorKind::InvalidCharEncoding));
    assert!(matches!(kind_of(from_uncompressed_data::<char>(&[0xC3])), ErrorKind::InvalidCharEncoding));
    assert!(matches!(kind_of(from_uncompressed_data::<char>(&[0xC3, 0x28])), ErrorKind::InvalidCharEncoding));
    assert!(matches!(kind_of(from_uncompressed_data::<String>(&[1, 0, 0, 0, 0, 0, 0, 0, 0xFF])), ErrorKind::InvalidUtf8Encoding(_)));
    match kind_of(from_uncompressed_data::<u32>(&[1, 2, 3])) {
        ErrorKind::Io(e) => assert_eq!(e.kind(), std::io::ErrorKind::UnexpectedEof),
        other => panic!("expected an Io error, got {other}"),
    }
    // a variant that the type does not have
    assert!(matches!(kind_of(from_uncompressed_data::<Kind>(&[9, 0, 0, 0])), ErrorKind::Custom(_)));
}

#[test]
fn build_063_a_length_that_the_data_does_not_hold_is_an_error_and_allocates_nothing_like_it() {
    // the lengths: the largest u64, a terabyte, and a few that fit in memory but not in the data
    for len in [u64::MAX, u64::MAX / 2, 1 << 40, 1 << 33, 100_000, 3] {
        let mut bytes = len.to_le_bytes().to_vec();
        bytes.extend_from_slice(&[1, 2]);
        assert!(from_uncompressed_data::<String>(&bytes).is_err(), "String of {len}");
        assert!(from_uncompressed_data::<Vec<u8>>(&bytes).is_err(), "Vec<u8> of {len}");
        assert!(from_uncompressed_data::<Vec<u64>>(&bytes).is_err(), "Vec<u64> of {len}");
        assert!(from_uncompressed_data::<Vec<String>>(&bytes).is_err(), "Vec<String> of {len}");
        assert!(from_uncompressed_data::<HashMap<u32, u32>>(&bytes).is_err(), "HashMap of {len}");
        assert!(from_uncompressed_data::<BTreeMap<String, Vec<u8>>>(&bytes).is_err(), "BTreeMap of {len}");
    }
}

#[test]
fn build_063_values_that_nest_too_deep_are_an_error_not_a_stack_overflow() {
    let deeper = [1u8, 0, 0, 0];
    let leaf = [0u8, 0, 0, 0];
    let levels = |n: usize| -> Vec<u8> {
        let mut bytes = deeper.repeat(n);
        bytes.extend_from_slice(&leaf);
        bytes
    };
    let ok = levels(100);
    let value: Nest = from_uncompressed_data(&ok).expect("100 levels are fine");
    assert_eq!(raw(&value), ok);
    match kind_of(from_uncompressed_data::<Nest>(&levels(100_000))) {
        ErrorKind::Custom(message) => assert!(message.contains("nest"), "{message}"),
        other => panic!("expected the nesting error, got {other}"),
    }
}

#[test]
fn build_063_a_dump_that_is_cut_short_is_an_error() {
    let bytes = raw(&tiny_set());
    assert!(from_uncompressed_data::<SyntaxSet>(&bytes).is_ok());
    for cut in 0..bytes.len() {
        assert!(from_uncompressed_data::<SyntaxSet>(&bytes[..cut]).is_err(), "cut at {cut} of {}", bytes.len());
    }
}

#[test]
fn build_063_a_dump_with_a_flipped_bit_is_a_value_or_an_error_never_a_panic() {
    let bytes = raw(&tiny_set());
    for at in 0..bytes.len() {
        for bit in 0..8 {
            let mut flipped = bytes.clone();
            flipped[at] ^= 1 << bit;
            // either answer is fine; reaching the end of the loop is the test
            let _ = from_uncompressed_data::<SyntaxSet>(&flipped);
        }
    }
}

#[test]
fn build_063_a_compressed_dump_is_cut_short_or_flipped_without_a_panic() {
    let value: Vec<(String, Option<u32>)> = (0..200).map(|i| (format!("entry {i}"), (i % 3 != 0).then_some(i))).collect();
    let bytes = dump_binary(&value);
    let back: Vec<(String, Option<u32>)> = from_reader(&bytes[..]).expect("the dump is read");
    assert_eq!(back, value);
    // without its last bytes the stream may still hold the whole value, but half of it never does
    for cut in 0..bytes.len() / 2 {
        assert!(from_reader::<Vec<(String, Option<u32>)>, _>(&bytes[..cut]).is_err(), "cut at {cut} of {}", bytes.len());
    }
    for at in 0..bytes.len() {
        for bit in [0, 3, 7] {
            let mut flipped = bytes.clone();
            flipped[at] ^= 1 << bit;
            let _ = from_reader::<Vec<(String, Option<u32>)>, _>(&flipped[..]);
        }
    }
}
