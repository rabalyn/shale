//! The vendored `hayro` 0.10 and Shale's changes to it (SEC-045, SEC-098, BUILD-071, #1278). Each case is a small PDF made in the
//! test, one per hang or crash that upstream fixed (the issue numbers are LaurenzV/hayro's): a test that needs the fix ends,
//! the unfixed code runs for ever or panics. Nothing is timed; the work is counted.

use super::view::render_pages;
use hayro::hayro_syntax::content::UntypedIter;
use hayro::hayro_syntax::Pdf;

/// A one-page PDF with the content stream `content` (object 4, with `stream_dict` added to its dictionary), the page
/// resources `resources` and `extra` as objects 5, 6, ...
fn raw_pdf(content: &[u8], stream_dict: &str, resources: &str, extra: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << {resources} >> >>").into_bytes(),
    ];
    let mut stream = format!("<< /Length {} {stream_dict} >>\nstream\n", content.len()).into_bytes();
    stream.extend_from_slice(content);
    stream.extend_from_slice(b"\nendstream");
    objects.push(stream);
    objects.extend(extra.iter().map(|o| o.clone().into_bytes()));
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for o in &offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).as_bytes());
    out
}

/// The number of instructions the content stream of the one page gives, read with the untyped iterator.
fn instruction_count(content: &[u8]) -> usize {
    let mut iter = UntypedIter::new(content);
    let mut n = 0;
    while iter.next().is_some() {
        n += 1;
    }
    n
}

/// Whether any pixel of the rendered page is darker than the white background.
fn has_ink(img: &eframe::egui::ColorImage) -> bool {
    img.pixels.iter().any(|p| p.r() < 128 && p.g() < 128 && p.b() < 128)
}

// spec: SEC-098
#[test]
fn sec_098_a_dash_pattern_with_a_negative_length_is_drawn_solid_and_the_page_ends() {
    // hayro#1971: the lengths of `[-3 2]` sum to a negative number and kurbo never came back. The pattern is dropped, the line is solid.
    for content in ["[-3 2] 0 d 4 w 0 50 m 100 50 l S", "[3 -2] 0 d 4 w 0 50 m 100 50 l S", "[-5 -5] 2 d 4 w 0 50 m 100 50 l S"] {
        let r = render_pages(raw_pdf(content.as_bytes(), "", "", &[]), 1, 1.0).unwrap();
        assert!(has_ink(&r.images[0]), "{content}: the line is drawn");
        // solid: every pixel of the middle row between the ends is dark
        let img = &r.images[0];
        let row = img.size[1] / 2;
        assert!((10..90).all(|x| img.pixels[row * img.size[0] + x].r() < 128), "{content}: no gap in the line");
    }
}

// spec: SEC-098
#[test]
fn sec_098_a_negative_dash_pattern_of_a_graphics_state_dictionary_ends_too() {
    let r = render_pages(raw_pdf(b"/G gs 4 w 0 50 m 100 50 l S", "", "/ExtGState << /G << /D [[-3 2] 0] >> >>", &[]), 1, 1.0).unwrap();
    assert!(has_ink(&r.images[0]));
}

// spec: SEC-098
#[test]
fn sec_098_an_ordinary_dash_pattern_still_draws_dashes() {
    let r = render_pages(raw_pdf(b"[10 10] 0 d 4 w 0 50 m 100 50 l S", "", "", &[]), 1, 1.0).unwrap();
    let img = &r.images[0];
    let row = img.size[1] / 2;
    let dark = (0..100).filter(|x| img.pixels[row * img.size[0] + x].r() < 128).count();
    assert!((20..80).contains(&dark), "a dashed line has gaps and dashes, {dark} dark pixels of 100");
}

// spec: SEC-098
#[test]
fn sec_098_inline_images_each_followed_by_a_comment_with_ei_are_read_in_one_pass() {
    // hayro#1610: the end of an inline image was looked for by reading the rest of the content, which holds more inline images,
    // so the time doubled with each of them and a long chain overflowed the stack. 3000 images, each with a comment that holds `EI`.
    let line = "q BI /W 1 /H 1 /BPC 8 /CS /G ID x EI Q %EI\n";
    let mut content = line.repeat(3000);
    content.push_str("(x) Tj\n");
    let n = instruction_count(content.as_bytes());
    // one image is BI, then the operators of its line
    assert!(n >= 3000, "{n} instructions");
    // the same content on a page renders
    assert!(render_pages(raw_pdf(content.as_bytes(), "", "", &[]), 1, 1.0).is_ok());
}

// spec: SEC-098
#[test]
fn sec_098_inline_image_data_made_of_ei_words_is_read_in_a_time_that_does_not_grow_with_the_square_of_its_size() {
    // hayro#1610 (3): one image whose data is `EI ` 20000 times, then a byte, then the real end. Every false end used to start a new walk
    // over all that follows (a quadratic time). What matters is that the reading ends and gives instructions.
    let mut content = b"q BI /W 1 /H 1 /BPC 8 /CS /G ID ".to_vec();
    content.extend(b"EI ".repeat(20_000));
    content.extend_from_slice(b"\x80 EI Q");
    assert!(instruction_count(&content) >= 1);
}

// spec: SEC-098
#[test]
fn sec_098_an_inline_image_without_any_valid_end_gives_no_image_and_stops_the_reading() {
    let mut content = b"q BI /W 1 /H 1 /BPC 8 /CS /G ID ".to_vec();
    content.extend(b"xEIx".repeat(50_000));
    // no `EI` is followed by white space: the data runs to the end of the content and the BI gives no instruction
    assert!(instruction_count(&content) <= 1);
}

/// A lattice mesh (type 5) with `/VerticesPerRow 0` and some vertex bytes.
fn lattice_pdf(vertices_per_row: u32) -> Vec<u8> {
    let data: Vec<u8> = (0..64u8).collect();
    let shading = {
        let mut s = format!("<< /ShadingType 5 /ColorSpace /DeviceGray /BitsPerCoordinate 8 /BitsPerComponent 8 /VerticesPerRow {vertices_per_row} /Decode [0 100 0 100 0 1] /Length {} >>\nstream\n", data.len()).into_bytes();
        s.extend_from_slice(&data);
        s.extend_from_slice(b"\nendstream");
        // the bytes are all below 0x80, so they are the same as characters
        s.iter().map(|&b| b as char).collect::<String>()
    };
    raw_pdf(b"/Sh0 sh", "", "/Shading << /Sh0 5 0 R >>", &[shading])
}

// spec: SEC-098
#[test]
fn sec_098_a_lattice_mesh_with_zero_vertices_per_row_is_drawn_as_nothing_and_the_page_ends() {
    // hayro#1749: zero vertices per row never advanced the reader and appended empty rows for ever (memory and time without bound)
    let pdf = lattice_pdf(0);
    assert!(render_pages(pdf, 1, 1.0).is_ok());
    // a mesh with a row of two vertices is read as before
    assert!(render_pages(lattice_pdf(2), 1, 1.0).is_ok());
}

// spec: SEC-098
#[test]
fn sec_098_text_far_outside_the_page_is_drawn_without_a_panic() {
    // hayro#1864: the position of a cached glyph was added in 32 bits and overflowed for a glyph far off the page (a panic with overflow
    // checks, a wrong place without). The font is one of the 14 that hayro embeds.
    let font = "/Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >>";
    // 2147483647 is i32::MAX in x; 2147483760 puts the baseline below i32::MIN in device space
    let far = ["10 2147483760 Td", "10 -2147483760 Td", "2147483647 10 Td", "-2147483647 10 Td", "1000000000000 1000000000000 Td", "-1000000000000 -1000000000000 Td"];
    for td in far {
        // a rectangle after the text: the far glyphs must not stop the rest of the page from being drawn
        let content = format!("BT /F1 24 Tf {td} (Hello jWQ) Tj ET 40 40 20 20 re f");
        let r = render_pages(raw_pdf(content.as_bytes(), "", font, &[]), 1, 1.0).unwrap_or_else(|e| panic!("{td}: {e}"));
        assert!(has_ink(&r.images[0]), "{td}: the content after the far text is drawn");
        // the far glyphs draw nothing on the page itself: the only ink is the rectangle (20 x 20 points, a little over 400 pixels)
        let dark = r.images[0].pixels.iter().filter(|p| p.r() < 128).count();
        assert!((300..=500).contains(&dark), "{td}: {dark} dark pixels");
    }
}

/// A raw deflate stream (in a zlib wrapper) of `n` zero bytes: one literal, then matches of 258 bytes at distance 1, in a block of
/// fixed Huffman codes. A few hundred kilobytes for a hundred and thirty million bytes of output; `n` must be 1 plus a multiple of 258.
fn zeros_deflated(n: usize) -> Vec<u8> {
    assert_eq!((n - 1) % 258, 0);
    struct Bits {
        out: Vec<u8>,
        used: u8,
    }
    impl Bits {
        /// A Huffman code, most significant bit first.
        fn code(&mut self, code: u32, len: u8) {
            for i in (0..len).rev() {
                self.bit(((code >> i) & 1) as u8);
            }
        }
        fn bit(&mut self, b: u8) {
            if self.used == 0 {
                self.out.push(0);
            }
            *self.out.last_mut().expect("a byte was pushed") |= b << self.used;
            self.used = (self.used + 1) % 8;
        }
    }
    let mut bits = Bits { out: vec![0x78, 0x01], used: 0 };
    bits.bit(1); // the last block
    bits.bit(1); // fixed Huffman codes: the type 01, written low bit first
    bits.bit(0);
    bits.code(0x30, 8); // the literal 0
    for _ in 0..(n - 1) / 258 {
        bits.code(0xC0 + (285 - 280), 8); // length 258
        bits.code(0, 5); // distance 1
    }
    bits.code(0, 7); // the end of the block
    bits.out
}

/// What the decoded content stream of a page is: `None` when the stream was refused.
fn decoded_len(pdf: Vec<u8>) -> Option<usize> {
    let doc = Pdf::new(pdf).expect("a readable PDF");
    let pages = doc.pages();
    pages[0].page_stream().map(<[u8]>::len)
}

// spec: SEC-045
#[test]
fn sec_045_a_flate_stream_within_the_cap_is_inflated_and_one_over_it_is_refused() {
    // the cap is 128 MiB (hayro-syntax `MAX_INFLATED`); a few kilobytes of zeros ask for more. The zeros are white space of a content stream.
    let small = 1 + 258 * 1000;
    let deflated = zeros_deflated(small);
    assert!(deflated.len() < 2000, "{} bytes", deflated.len());
    assert_eq!(decoded_len(raw_pdf(&deflated, "/Filter /FlateDecode", "", &[])), Some(small));

    let cap: usize = 128 << 20;
    let over = 1 + 258 * (cap / 258 + 1);
    assert!(over > cap && over - cap < 258);
    let bomb = zeros_deflated(over);
    assert!(bomb.len() < 2 << 20, "the stream in the file is small: {} bytes", bomb.len());
    assert_eq!(decoded_len(raw_pdf(&bomb, "/Filter /FlateDecode", "", &[])), None, "a stream that inflates to more than the cap is refused");
    // and the page with it is still drawn (as an empty page), not hung or killed
    assert!(render_pages(raw_pdf(&bomb, "/Filter /FlateDecode", "", &[]), 1, 1.0).is_ok());
}

// spec: SEC-045
#[test]
fn sec_045_a_flate_stream_just_under_the_cap_is_inflated() {
    let cap: usize = 128 << 20;
    let at = 1 + 258 * (cap / 258 - 1);
    assert!(at <= cap && cap - at < 258 * 2);
    // `at` is the longest run the helper can make under the cap: all of it comes out
    assert_eq!(decoded_len(raw_pdf(&zeros_deflated(at), "/Filter /FlateDecode", "", &[])), Some(at));
}

/// A device that counts what is filled.
#[derive(Default)]
struct Filled(usize);

impl<'a> hayro::hayro_interpret::Device<'a> for Filled {
    fn draw_path(&mut self, _: &hayro::hayro_interpret::kurbo::BezPath, _: hayro::hayro_interpret::DrawProps<'a>, _: &hayro::hayro_interpret::DrawMode) {
        self.0 += 1;
    }
    fn draw_rect(&mut self, _: &hayro::hayro_interpret::kurbo::Rect, _: hayro::hayro_interpret::DrawProps<'a>, _: &hayro::hayro_interpret::DrawMode) {
        self.0 += 1;
    }
    fn push_clip_path(&mut self, _: &hayro::hayro_interpret::ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<hayro::hayro_interpret::SoftMask<'a>>, _: hayro::hayro_interpret::BlendMode, _: bool, _: bool) {}
    fn draw_glyph_run(&mut self, _: &hayro::hayro_interpret::font::GlyphRun<'_, 'a>, _: hayro::hayro_interpret::DrawProps<'a>, _: &hayro::hayro_interpret::DrawMode) {}
    fn draw_image(&mut self, _: hayro::hayro_interpret::Image<'a, '_>, _: hayro::hayro_interpret::ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// How many fills the interpreter reports for a page of three rectangles.
fn fills_of_three_rectangles() -> usize {
    use hayro::hayro_interpret::kurbo::{Affine, Rect};
    use hayro::hayro_interpret::{interpret_page, Context, InterpreterCache, InterpreterSettings};
    let doc = Pdf::new(raw_pdf(b"0 0 10 10 re f 0 0 20 20 re f 0 0 30 30 re f", "", "", &[])).expect("a readable PDF");
    let cache = InterpreterCache::new();
    let page = &doc.pages()[0];
    let mut ctx = Context::new(Affine::IDENTITY, Rect::new(0.0, 0.0, 100.0, 100.0), &cache, page.xref(), InterpreterSettings::default());
    let mut device = Filled::default();
    interpret_page(page, &mut ctx, &mut device);
    device.0
}

// spec: SEC-045
#[test]
fn sec_045_the_interpreter_stops_at_the_next_instruction_when_its_deadline_has_passed() {
    // the patch of hayro-interpret (`set_deadline`): a deadline that has passed ends every content stream before its next instruction
    hayro::hayro_interpret::set_deadline(None);
    assert_eq!(fills_of_three_rectangles(), 3);
    hayro::hayro_interpret::set_deadline(Some(std::time::Instant::now()));
    let stopped = fills_of_three_rectangles();
    hayro::hayro_interpret::set_deadline(None);
    assert_eq!(stopped, 0);
    assert_eq!(fills_of_three_rectangles(), 3, "a cleared deadline draws again");
}
