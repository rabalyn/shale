use crate::compress::{inflate, percent_decode, unpack_page, zap_gremlins, Budget, Unpack};
use crate::error::Error;
use crate::testkit::{compress_page, encode_uri_component};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;

fn budget() -> Budget {
    Budget::new(1 << 20)
}

// spec: DIO-004
#[test]
fn dio_004_a_compressed_page_goes_through_base64_deflate_and_percent_decoding() {
    let xml = "<mxGraphModel a=\"Caf\u{e9} \u{2014} \u{fc} 100% &amp; more\"><root/></mxGraphModel>";
    let text = compress_page(xml);
    assert!(text.is_ascii());
    assert_eq!(unpack_page(&text, &mut budget()).unwrap(), xml);
}

// spec: DIO-004
#[test]
fn dio_004_white_space_in_the_base64_and_missing_padding_are_forgiven() {
    let xml = "<mxGraphModel><root><mxCell id=\"0\"/></root></mxGraphModel>";
    let text = compress_page(xml);
    let spaced: String = text.as_bytes().chunks(7).map(|c| format!("{}\n  ", String::from_utf8_lossy(c))).collect();
    assert_eq!(unpack_page(&spaced, &mut budget()).unwrap(), xml);
    let unpadded = text.trim_end_matches('=');
    assert_eq!(unpack_page(unpadded, &mut budget()).unwrap(), xml);
}

// spec: DIO-004
#[test]
fn dio_004_a_page_wrapped_as_zlib_is_read_too() {
    let xml = "<mxGraphModel><root/></mxGraphModel>";
    let bytes = miniz_oxide::deflate::compress_to_vec_zlib(encode_uri_component(xml).as_bytes(), 6);
    assert_eq!(unpack_page(&STANDARD.encode(bytes), &mut budget()).unwrap(), xml);
}

// spec: DIO-004
#[test]
fn dio_004_control_characters_are_removed_but_tab_and_line_breaks_stay() {
    assert_eq!(zap_gremlins("a\u{1}b\tc\nd\re\u{c}f\u{1f}"), "ab\tc\nd\ref");
    let text = compress_page("<a v=\"x\u{2}y\"/>");
    assert_eq!(unpack_page(&text, &mut budget()).unwrap(), "<a v=\"xy\"/>");
}

// spec: DIO-004
#[test]
fn dio_004_broken_base64_and_a_stream_that_does_not_inflate_are_errors() {
    assert_eq!(unpack_page("this is !! not base64", &mut budget()), Err(Error::BadBase64));
    assert_eq!(unpack_page(&STANDARD.encode([0xFFu8; 8]), &mut budget()), Err(Error::BadDeflate));
}

// spec: DIO-004, DIO-013
#[test]
fn dio_013_inflated_bytes_that_are_no_percent_encoded_utf8_are_an_error() {
    let bad_utf8 = STANDARD.encode(miniz_oxide::deflate::compress_to_vec(b"%FF", 6));
    assert_eq!(unpack_page(&bad_utf8, &mut budget()), Err(Error::BadPercent));
    let bad_escape = STANDARD.encode(miniz_oxide::deflate::compress_to_vec(b"100% sure", 6));
    assert_eq!(unpack_page(&bad_escape, &mut budget()), Err(Error::BadPercent));
}

// spec: DIO-012
#[test]
fn dio_012_a_deflate_bomb_is_stopped_at_the_budget_and_never_produces_more() {
    let bomb = miniz_oxide::deflate::compress_to_vec(&vec![b'a'; 8 * 1024 * 1024], 9);
    assert!(bomb.len() < 64 * 1024, "the bomb is small: {}", bomb.len());
    for max in [1usize, 100, 4096] {
        match inflate(&bomb, false, max) {
            Err(Unpack::TooBig { produced }) => assert!(produced <= max, "{produced} bytes were produced for a limit of {max}"),
            other => panic!("a bomb passed a limit of {max}: {other:?}"),
        }
    }
    let mut small = Budget::new(4096);
    assert_eq!(unpack_page(&STANDARD.encode(bomb.as_slice()), &mut small), Err(Error::UnpackedTooLarge { limit: 4096 }));
    assert_eq!(small.left(), 4096, "nothing was spent");
}

// spec: DIO-012
#[test]
fn dio_012_data_below_the_limit_is_unpacked_and_data_over_it_is_not() {
    let data = vec![b'x'; 5000];
    let packed = miniz_oxide::deflate::compress_to_vec(&data, 6);
    assert_eq!(inflate(&packed, false, 6000).unwrap(), data);
    assert!(matches!(inflate(&packed, false, 4999), Err(Unpack::TooBig { .. })));
}

// spec: DIO-012
#[test]
fn dio_012_the_budget_is_shared_by_all_pages_of_a_file() {
    let page = "x".repeat(600);
    let text = compress_page(&page);
    let mut budget = Budget::new(1000);
    assert_eq!(unpack_page(&text, &mut budget).unwrap(), page);
    assert_eq!(budget.left(), 400);
    assert_eq!(unpack_page(&text, &mut budget), Err(Error::UnpackedTooLarge { limit: 1000 }));
    assert_eq!(budget.left(), 400, "a refused page spends nothing");
    assert_eq!(budget.take(401), Err(Error::UnpackedTooLarge { limit: 1000 }));
    budget.take(400).unwrap();
    assert_eq!(budget.left(), 0);
}

// spec: DIO-013
#[test]
fn dio_013_percent_decoding_follows_decode_uri_component() {
    assert_eq!(percent_decode(b"a%20b+c", 100).unwrap(), "a b+c");
    assert_eq!(percent_decode(b"%E2%82%AC%C3%A9", 100).unwrap(), "\u{20ac}\u{e9}");
    assert_eq!(percent_decode("\u{e9}%41".as_bytes(), 100).unwrap(), "\u{e9}A", "a character that is not escaped stays");
    for bad in [&b"%"[..], b"%4", b"%zz", b"%4g", b"%FF", b"%C3"] {
        assert_eq!(percent_decode(bad, 100), Err(Unpack::Damaged), "{}", String::from_utf8_lossy(bad));
    }
}

// spec: DIO-013
#[test]
fn dio_013_percent_decoding_is_stopped_at_the_limit_while_it_runs() {
    assert_eq!(percent_decode(b"%41%41%41%41", 4).unwrap(), "AAAA");
    assert_eq!(percent_decode(b"%41%41%41%41", 3), Err(Unpack::TooBig { produced: 3 }));
}
