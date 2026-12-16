//! Builders and fixtures of the tests: files are written as strings or made here, never taken from anywhere else.

use crate::limits::Limits;
use crate::png;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;

/// A flowchart with a swimlane, edges with waypoints, a wrapper with placeholders and a hidden layer (`tests/fixtures/`).
pub const FLOWCHART: &str = include_str!("../tests/fixtures/flowchart.drawio");

/// Two plain pages (`tests/fixtures/`); the tests compress them themselves.
pub const TWO_PAGES: &str = include_str!("../tests/fixtures/two-pages.drawio");

/// The limits of the standard with every size of a test small where the test needs it.
pub fn small() -> Limits {
    Limits { file_bytes: 1 << 20, unpacked_bytes: 1 << 20, ..Limits::STANDARD }
}

/// An `<mxGraphModel>` with the root cell, one layer (`1`) and the given cells.
pub fn model(cells: &str) -> String {
    format!("<mxGraphModel dx=\"10\" dy=\"20\" grid=\"1\" page=\"1\" pageWidth=\"300\" pageHeight=\"200\"><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/>{cells}</root></mxGraphModel>")
}

/// A vertex cell below the layer.
pub fn vertex(id: &str, value: &str) -> String {
    format!("<mxCell id=\"{id}\" value=\"{value}\" style=\"\" vertex=\"1\" parent=\"1\"><mxGeometry x=\"1\" y=\"2\" width=\"30\" height=\"40\" as=\"geometry\"/></mxCell>")
}

/// A plain mxfile with one `<diagram>` per `(name, model)`; the ids are `p1`, `p2`, …
pub fn mxfile<S: AsRef<str>>(pages: &[(&str, S)]) -> String {
    let body: String = pages.iter().enumerate().map(|(i, (name, model))| format!("<diagram id=\"p{}\" name=\"{name}\">{}</diagram>", i + 1, model.as_ref())).collect();
    format!("<mxfile host=\"test\" version=\"1\">{body}</mxfile>")
}

/// `encodeURIComponent` of JavaScript: every byte but the unreserved ones is `%XX`.
pub fn encode_uri_component(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The text of a compressed page: `base64( deflateRaw( encodeURIComponent( xml ) ) )`.
pub fn compress_page(xml: &str) -> String {
    STANDARD.encode(miniz_oxide::deflate::compress_to_vec(encode_uri_component(xml).as_bytes(), 6))
}

/// An mxfile whose pages are compressed.
pub fn compressed_mxfile<S: AsRef<str>>(pages: &[(&str, S)]) -> String {
    let body: String = pages.iter().enumerate().map(|(i, (name, model))| format!("<diagram id=\"p{}\" name=\"{name}\">{}</diagram>", i + 1, compress_page(model.as_ref()))).collect();
    format!("<mxfile host=\"test\" compressed=\"true\">{body}</mxfile>")
}

/// A PNG chunk with its length and its CRC.
pub fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    let mut body = kind.to_vec();
    body.extend_from_slice(data);
    out.extend_from_slice(&body);
    out.extend_from_slice(&png::crc32(&body).to_be_bytes());
    out
}

/// A PNG made of the given chunks between the signature and `IEND`.
pub fn png_file(chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut out = png::SIGNATURE.to_vec();
    for chunk in chunks {
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}

/// A `tEXt` chunk with the keyword `mxfile` and the percent-encoded XML, as draw.io writes it.
pub fn mxfile_text_chunk(xml: &str) -> Vec<u8> {
    let mut data = b"mxfile\0".to_vec();
    data.extend_from_slice(encode_uri_component(xml).as_bytes());
    png_chunk(b"tEXt", &data)
}

/// A `.drawio.png`: a header-like chunk, the text chunk and some picture data.
pub fn drawio_png(xml: &str) -> Vec<u8> {
    png_file(&[png_chunk(b"IHDR", &[0; 13]), mxfile_text_chunk(xml), png_chunk(b"IDAT", &[1, 2, 3, 4])])
}

/// The text of an attribute value.
pub fn attribute_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A `.drawio.svg`: the mxfile in the `content` attribute of the root, and a picture behind it.
pub fn drawio_svg(xml: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" version=\"1.1\" width=\"10px\" height=\"10px\" content=\"{}\"><defs/><g><rect x=\"0\" y=\"0\" width=\"10\" height=\"10\"/></g></svg>",
        attribute_escape(xml)
    )
}

/// A vertex in the layer `1` with a style and a box.
pub fn shape(id: &str, style: &str, x: f64, y: f64, w: f64, h: f64) -> String {
    shape_in(id, "1", style, x, y, w, h)
}

/// A vertex in any parent.
pub fn shape_in(id: &str, parent: &str, style: &str, x: f64, y: f64, w: f64, h: f64) -> String {
    format!("<mxCell id=\"{id}\" value=\"{id}\" style=\"{style}\" vertex=\"1\" parent=\"{parent}\"><mxGeometry x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\" as=\"geometry\"/></mxCell>")
}

/// An edge in the layer `1`; `inside` is the content of its geometry (points, offsets) and `geometry` the attributes of it.
pub fn edge(id: &str, style: &str, source: &str, target: &str, geometry: &str, inside: &str) -> String {
    format!("<mxCell id=\"{id}\" value=\"\" style=\"{style}\" edge=\"1\" parent=\"1\" source=\"{source}\" target=\"{target}\"><mxGeometry relative=\"1\" {geometry} as=\"geometry\">{inside}</mxGeometry></mxCell>")
}

/// The diagram of the cells, one page.
pub fn diagram(cells: &str) -> crate::model::Diagram {
    crate::model::Diagram::read(mxfile(&[("P", model(cells))]).as_bytes(), &small()).expect("the test file reads")
}

/// The first page of the cells as a display list.
pub fn render(cells: &str) -> crate::scene::Rendered {
    crate::scene::display_page(&diagram(cells), 0, &small()).expect("the test page renders")
}

/// The item with this id.
pub fn item<'a>(rendered: &'a crate::scene::Rendered, id: &str) -> &'a shale_source_protocol::DisplayItem {
    rendered.page.items.iter().find(|i| i.id == id).expect("the item is on the page")
}

/// A tiny PNG header as base64 (no image data: only the signature and the size are read), `w` by `h` pixels.
pub fn png_base64(w: u32, h: u32) -> String {
    let mut bytes = png::SIGNATURE.to_vec();
    bytes.extend_from_slice(&13u32.to_be_bytes());
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&w.to_be_bytes());
    bytes.extend_from_slice(&h.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    STANDARD.encode(bytes)
}

/// A PNG that passes the signature check of a picture and has the size `w` by `h` in its header; two sizes make two different pictures.
pub fn tiny_png(w: u32, h: u32) -> Vec<u8> {
    let mut header = Vec::new();
    header.extend_from_slice(&w.to_be_bytes());
    header.extend_from_slice(&h.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_file(&[png_chunk(b"IHDR", &header)])
}

/// A vertex that shows `png` as its picture.
pub fn picture_cell(id: &str, png: &[u8]) -> String {
    shape(id, &format!("shape=image;image=data:image/png,{};", STANDARD.encode(png)), 10.0, 10.0, 40.0, 40.0)
}
