use crate::container::{open, Container, Kind};
use crate::error::Error;
use crate::limits::Limits;
use crate::testkit::{compressed_mxfile, drawio_png, drawio_svg, encode_uri_component, model, mxfile, mxfile_text_chunk, png_chunk, png_file, small, FLOWCHART, TWO_PAGES};

fn read(text: &str) -> Container {
    open(text.as_bytes(), &small()).unwrap()
}

// spec: DIO-002
#[test]
fn dio_002_a_plain_mxfile_gives_its_attributes_and_its_page() {
    let found = read(FLOWCHART);
    assert_eq!(found.kind, Kind::Mxfile);
    assert!(found.attributes.contains(&("host".to_string(), "app.diagrams.net".to_string())));
    assert!(found.attributes.contains(&("etag".to_string(), "abc123".to_string())));
    assert!(found.attributes.contains(&("compressed".to_string(), "false".to_string())));
    assert_eq!(found.pages.len(), 1);
    let page = &found.pages[0];
    assert_eq!((page.id.as_deref(), page.name.as_deref(), page.compressed), (Some("page-flow"), Some("Order flow"), false));
    assert!(page.xml.starts_with("<mxGraphModel") && page.xml.ends_with("</mxGraphModel>"), "the text of the page as the file has it");
    assert!(page.xml.contains("&lt;b&gt;Stock&lt;/b&gt;"), "not decoded: it is XML text");
}

// spec: DIO-002, DIO-004
#[test]
fn dio_002_two_compressed_pages_give_the_same_xml_as_the_plain_file() {
    let plain = read(TWO_PAGES);
    assert_eq!(plain.pages.len(), 2);
    let pages: Vec<(&str, &str)> = plain.pages.iter().map(|p| (p.name.as_deref().unwrap(), p.xml.as_str())).collect();
    let packed = read(&compressed_mxfile(&pages));
    assert_eq!(packed.kind, Kind::Mxfile);
    assert_eq!(packed.pages.len(), 2);
    for (a, b) in plain.pages.iter().zip(&packed.pages) {
        assert_eq!(a.xml, b.xml);
        assert_eq!(a.name, b.name);
        assert!(!a.compressed && b.compressed);
    }
    assert_eq!(packed.pages[1].id.as_deref(), Some("p2"));
}

// spec: DIO-002
#[test]
fn dio_002_a_bare_model_is_one_page() {
    let text = model("");
    let found = read(&text);
    assert_eq!(found.kind, Kind::Model);
    assert!(found.attributes.is_empty());
    assert_eq!(found.pages.len(), 1);
    assert_eq!((found.pages[0].id.clone(), found.pages[0].name.clone(), found.pages[0].compressed), (None, None, false));
    assert_eq!(found.pages[0].xml, text);
}

// spec: DIO-002
#[test]
fn dio_002_the_kind_is_decided_by_the_content_and_not_by_a_name() {
    // an SVG, a PNG and a text file all come in as bytes without any name
    let xml = mxfile(&[("A", &model(""))]);
    assert_eq!(read(&drawio_svg(&xml)).kind, Kind::Svg);
    assert_eq!(open(&drawio_png(&xml), &small()).unwrap().kind, Kind::Png);
    assert_eq!(read(&xml).kind, Kind::Mxfile);
    // an ordinary SVG or another XML file is no draw.io file
    assert_eq!(open(b"<svg xmlns=\"http://www.w3.org/2000/svg\"><g/></svg>", &small()), Err(Error::NotDrawio));
    assert_eq!(open(b"<html><body/></html>", &small()), Err(Error::NotDrawio));
    assert_eq!(open(b"{\"a\": 1}", &small()), Err(Error::NotDrawio));
    assert_eq!(open(b"<mxfile/>", &small()), Err(Error::NotDrawio), "no page");
}

// spec: DIO-002
#[test]
fn dio_002_a_diagram_with_escaped_xml_as_its_text_is_a_plain_page_and_an_empty_one_has_no_text() {
    let found = read("<mxfile><diagram name=\"x\">&lt;mxGraphModel&gt;&lt;root/&gt;&lt;/mxGraphModel&gt;</diagram><diagram id=\"e\"/></mxfile>");
    assert_eq!(found.pages[0].xml, "<mxGraphModel><root/></mxGraphModel>");
    assert!(!found.pages[0].compressed);
    assert_eq!((found.pages[1].xml.as_str(), found.pages[1].compressed), ("", false));
}

// spec: DIO-003
#[test]
fn dio_003_utf8_with_or_without_a_byte_order_mark_is_read() {
    let xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}", mxfile(&[("Caf\u{e9}", &model(""))]));
    let plain = open(xml.as_bytes(), &small()).unwrap();
    let mut with_mark = vec![0xEF, 0xBB, 0xBF];
    with_mark.extend_from_slice(xml.as_bytes());
    assert_eq!(open(&with_mark, &small()).unwrap(), plain);
    assert_eq!(plain.pages[0].name.as_deref(), Some("Caf\u{e9}"));
}

// spec: DIO-003
#[test]
fn dio_003_utf16_is_refused_with_its_reason_and_other_bytes_are_not_text() {
    let xml = mxfile(&[("A", &model(""))]);
    let le: Vec<u8> = [0xFF, 0xFE].into_iter().chain(xml.encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let be: Vec<u8> = [0xFE, 0xFF].into_iter().chain(xml.encode_utf16().flat_map(u16::to_be_bytes)).collect();
    let no_mark: Vec<u8> = xml.encode_utf16().flat_map(u16::to_le_bytes).collect();
    for bytes in [le, be, no_mark] {
        let err = open(&bytes, &small()).unwrap_err();
        assert_eq!(err, Error::Utf16);
        assert!(err.to_string().contains("UTF-16"), "{err}");
    }
    assert_eq!(open(b"<mxfile host=\"\xff\"/>", &small()), Err(Error::NotUtf8));
}

// spec: DIO-006
#[test]
fn dio_006_a_drawio_svg_holds_the_mxfile_in_its_content_attribute() {
    let xml = mxfile(&[("A", &model(&crate::testkit::vertex("v", "x")))]);
    let found = read(&drawio_svg(&xml));
    assert_eq!(found.kind, Kind::Svg);
    assert_eq!(found.pages.len(), 1);
    assert_eq!(found.pages[0].name.as_deref(), Some("A"));
    assert_eq!(found.attributes, [("host".to_string(), "test".to_string()), ("version".to_string(), "1".to_string())]);
    // the standard DOCTYPE line of an SVG
    let with_doctype = drawio_svg(&xml).replacen("<svg", "<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\">\n<svg", 1);
    assert_eq!(read(&with_doctype).pages, found.pages);
    // one that holds entities is refused
    let hostile = with_doctype.replacen("\"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\">", "\"x.dtd\" [<!ENTITY a \"b\">]>", 1);
    assert_eq!(open(hostile.as_bytes(), &small()), Err(Error::Doctype));
}

// spec: DIO-006
#[test]
fn dio_006_an_svg_whose_content_is_no_mxfile_is_no_drawio_file() {
    assert_eq!(open(b"<svg xmlns=\"http://www.w3.org/2000/svg\" content=\"hello\"/>", &small()), Err(Error::NotDrawio));
    assert_eq!(open(b"<svg xmlns=\"http://www.w3.org/2000/svg\"><g/></svg>", &small()), Err(Error::NotDrawio));
    let nested = drawio_svg(&drawio_svg(&mxfile(&[("A", &model(""))])));
    assert_eq!(open(nested.as_bytes(), &small()), Err(Error::NotDrawio), "an svg inside an svg is not unpacked again");
}

// spec: DIO-005
#[test]
fn dio_005_a_drawio_png_holds_the_mxfile_in_a_percent_encoded_text_chunk() {
    let xml = mxfile(&[("Caf\u{e9}", &model(""))]);
    let found = open(&drawio_png(&xml), &small()).unwrap();
    assert_eq!(found.kind, Kind::Png);
    assert_eq!(found.pages[0].name.as_deref(), Some("Caf\u{e9}"));
    assert_eq!(found.pages.len(), 1);
}

// spec: DIO-005
#[test]
fn dio_005_ztxt_and_itxt_chunks_and_other_keywords_are_read() {
    let xml = mxfile(&[("A", &model(""))]);
    let text = encode_uri_component(&xml);
    let zlib = miniz_oxide::deflate::compress_to_vec_zlib(text.as_bytes(), 6);
    let mut ztxt = b"mxfile\0\0".to_vec();
    ztxt.extend_from_slice(&zlib);
    let mut itxt_plain = b"mxfile\0\0\0en\0Name\0".to_vec();
    itxt_plain.extend_from_slice(text.as_bytes());
    let mut itxt_packed = b"mxfile\0\x01\0\0\0".to_vec();
    itxt_packed.extend_from_slice(&zlib);
    let other = png_chunk(b"tEXt", b"Comment\0not the file");
    for chunk in [png_chunk(b"zTXt", &ztxt), png_chunk(b"iTXt", &itxt_plain), png_chunk(b"iTXt", &itxt_packed)] {
        let found = open(&png_file(&[other.clone(), chunk]), &small()).unwrap();
        assert_eq!((found.kind, found.pages.len()), (Kind::Png, 1));
    }
    // text that was never percent-encoded, with a `%` in it
    let raw = "<mxfile><diagram name=\"100% sure\"><mxGraphModel/></diagram></mxfile>";
    let mut data = b"mxfile\0".to_vec();
    data.extend_from_slice(raw.as_bytes());
    let found = open(&png_file(&[png_chunk(b"tEXt", &data)]), &small()).unwrap();
    assert_eq!(found.pages[0].name.as_deref(), Some("100% sure"));
}

// spec: DIO-005
#[test]
fn dio_005_a_png_without_the_text_is_no_drawio_file() {
    let none = png_file(&[png_chunk(b"IHDR", &[0; 13]), png_chunk(b"tEXt", b"Comment\0hello"), png_chunk(b"tEXt", b"no nul here"), png_chunk(b"IDAT", &[1, 2])]);
    assert_eq!(open(&none, &small()), Err(Error::NotDrawio));
}

// spec: DIO-005
#[test]
fn dio_005_a_wrong_checksum_and_a_chunk_that_lies_about_its_length_are_errors() {
    let xml = mxfile(&[("A", &model(""))]);
    let good = drawio_png(&xml);
    let text_at = 8 + 25;
    let mut bad_crc = good.clone();
    bad_crc[text_at + 12] ^= 0x01;
    assert_eq!(open(&bad_crc, &small()), Err(Error::BadPng("a chunk has a wrong checksum")));
    let mut bad_ihdr = good.clone();
    bad_ihdr[8 + 8] ^= 0xFF;
    assert_eq!(open(&bad_ihdr, &small()), Err(Error::BadPng("a chunk has a wrong checksum")), "every chunk that is passed is checked");
    for length in [0x7FFF_FFFFu32, 0xFFFF_FFFF, good.len() as u32] {
        let mut lying = good.clone();
        lying[text_at..text_at + 4].copy_from_slice(&length.to_be_bytes());
        assert_eq!(open(&lying, &small()), Err(Error::BadPng("a chunk is longer than the file")), "{length:#x}");
    }
}

// spec: DIO-005, DIO-020
#[test]
fn dio_005_a_png_cut_short_is_an_error_until_the_text_chunk_is_whole() {
    let xml = mxfile(&[("A", &model(""))]);
    let good = drawio_png(&xml);
    let text_end = 8 + 25 + mxfile_text_chunk(&xml).len();
    for cut in 8..good.len() {
        let result = open(&good[..cut], &small());
        if cut < text_end {
            assert!(matches!(result, Err(Error::BadPng(_))), "cut at {cut}: {result:?}");
        } else {
            assert!(result.is_ok(), "cut at {cut}: {result:?}");
        }
    }
}

// spec: DIO-012
#[test]
fn dio_012_a_compressed_text_chunk_is_unpacked_within_the_budget() {
    let bomb = miniz_oxide::deflate::compress_to_vec_zlib(&vec![b'a'; 8 * 1024 * 1024], 9);
    let mut data = b"mxfile\0\0".to_vec();
    data.extend_from_slice(&bomb);
    let limits = Limits { unpacked_bytes: 4096, ..small() };
    assert_eq!(open(&png_file(&[png_chunk(b"zTXt", &data)]), &limits), Err(Error::UnpackedTooLarge { limit: 4096 }));
}

// spec: DIO-012
#[test]
fn dio_012_the_budget_is_over_all_pages_and_plain_pages_count_too() {
    let page = format!("<m>{}</m>", "x".repeat(593));
    assert_eq!(page.len(), 600);
    let pages = [("A", page.as_str()), ("B", page.as_str()), ("C", page.as_str())];
    let limits = Limits { unpacked_bytes: 1500, ..small() };
    assert!(open(compressed_mxfile(&pages[..2]).as_bytes(), &limits).is_ok());
    let err = open(compressed_mxfile(&pages).as_bytes(), &limits).unwrap_err();
    assert_eq!(err, Error::InPage { page: 3, cause: Box::new(Error::UnpackedTooLarge { limit: 1500 }) });
    assert!(err.to_string().starts_with("Page 3 cannot be read."), "{err}");
    let plain = Limits { unpacked_bytes: 100, ..small() };
    let big = model(&"<mxCell/>".repeat(30));
    assert_eq!(open(mxfile(&[("A", big.as_str())]).as_bytes(), &plain), Err(Error::InPage { page: 1, cause: Box::new(Error::UnpackedTooLarge { limit: 100 }) }));
}

// spec: DIO-010
#[test]
fn dio_010_the_standard_limits_are_the_ones_of_the_spec() {
    let l = Limits::STANDARD;
    assert_eq!((l.file_bytes, l.unpacked_bytes, l.pages, l.cells_per_page), (32 << 20, 128 << 20, 200, 20_000));
    assert_eq!((l.text_chars, l.parent_depth, l.xml_depth), (10_000, 64, 64));
    assert_eq!((l.label_source_chars, l.cells_per_file, l.attributes_per_element, l.attributes_per_file, l.namespaces_per_document), (100_000, 200_000, 1_000, 2_000_000, 100));
    assert_eq!(Limits::default(), l);
}

// spec: DIO-011
#[test]
fn dio_011_a_file_over_the_limit_and_an_empty_file_are_refused() {
    let file = Limits { file_bytes: 10, ..small() };
    assert_eq!(open(&[b'x'; 11], &file), Err(Error::FileTooLarge { limit: 10 }));
    assert_eq!(open(&[b'x'; 10], &file), Err(Error::NotDrawio), "ten bytes are within the limit");
    assert_eq!(open(b"", &small()), Err(Error::Empty));
    let text = Error::FileTooLarge { limit: 32 * 1024 * 1024 }.to_string();
    assert_eq!(text, "The file is larger than 32 MiB.");
}

// spec: DIO-014
#[test]
fn dio_014_a_file_with_more_pages_than_the_limit_is_refused() {
    let three = mxfile(&[("A", &model("")), ("B", &model("")), ("C", &model(""))]);
    let pages = Limits { pages: 2, ..small() };
    assert_eq!(open(three.as_bytes(), &pages), Err(Error::TooManyPages { limit: 2 }));
    assert_eq!(open(three.as_bytes(), &Limits { pages: 3, ..small() }).unwrap().pages.len(), 3);
}

// spec: DIO-019
#[test]
fn dio_019_error_texts_are_plain_sentences_without_the_file() {
    let secret = "SECRET-NAME-IN-THE-FILE";
    let attempts: [Error; 4] = [
        open(format!("<mxfile><diagram>{secret} !!</diagram></mxfile>").as_bytes(), &small()).unwrap_err(),
        open(format!("<mxfile {secret}=\"1\"><").as_bytes(), &small()).unwrap_err(),
        open(format!("<{secret}/>").as_bytes(), &small()).unwrap_err(),
        open(format!("<mxfile>&{secret};</mxfile>").as_bytes(), &small()).unwrap_err(),
    ];
    for err in attempts {
        let text = err.to_string();
        assert!(!text.contains(secret), "{text}");
        assert!(text.ends_with('.') && text.chars().next().is_some_and(char::is_uppercase), "a sentence: {text}");
    }
}

// spec: DIO-006
#[test]
fn dio_006_a_content_attribute_that_is_percent_encoded_is_decoded_under_the_budget() {
    let xml = mxfile(&[("Caf\u{e9}", &model(&crate::testkit::vertex("v", "x")))]);
    let plain = read(&drawio_svg(&xml));
    let encoded = encode_uri_component(&xml);
    assert!(encoded.starts_with('%'));
    let found = read(&drawio_svg(&encoded));
    assert_eq!((found.kind, &found.pages, &found.attributes), (Kind::Svg, &plain.pages, &plain.attributes));
    assert_eq!(found.pages[0].name.as_deref(), Some("Caf\u{e9}"));
    assert_eq!(open(drawio_svg("%zz<mxfile/>").as_bytes(), &small()), Err(Error::BadPercent));
    assert_eq!(open(drawio_svg("%E2%82").as_bytes(), &small()), Err(Error::BadPercent));
    assert_eq!(open(drawio_svg("%41%41").as_bytes(), &small()), Err(Error::NotDrawio), "decoded, it is no mxfile");
    let tight = Limits { unpacked_bytes: 50, ..small() };
    assert_eq!(open(drawio_svg(&encoded).as_bytes(), &tight), Err(Error::UnpackedTooLarge { limit: 50 }));
}
