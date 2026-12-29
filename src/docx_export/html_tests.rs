//! DOCX-028: the words of an HTML block are in the Word file, whatever its tags were. They need the real pandoc and skip, with a
//! printed note, without it. Every note was also run by hand with pandoc 3.11 and the filter.

use super::{export, Job};
use crate::import::docx_look::{child, val, W};
use crate::vault::Vault;
use roxmltree::Document;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// What the export of a note made.
pub(super) struct Made {
    /// the text of each paragraph of `word/document.xml`, a line break as a newline
    pub(super) paragraphs: Vec<String>,
    document: String,
    files: Vec<(String, Vec<u8>)>,
    /// the warnings of the job, and those that the export added
    warnings: Vec<String>,
}

impl Made {
    fn has(&self, words: &str) -> bool {
        self.paragraphs.iter().any(|p| p.contains(words))
    }

    fn media(&self) -> usize {
        self.files.iter().filter(|(n, _)| n.starts_with("word/media/")).count()
    }

    fn file(&self, name: &str) -> String {
        self.files.iter().find(|(n, _)| n == name).map(|f| String::from_utf8_lossy(&f.1).into_owned()).unwrap_or_default()
    }

    /// The `w:jc` of the first paragraph that has `words`, None when it has none.
    fn aligned(&self, words: &str) -> Option<String> {
        let xml = self.document.split("</w:p>").zip(&self.paragraphs).find(|(_, text)| text.contains(words)).map(|(xml, _)| xml)?;
        let at = xml.find("<w:jc w:val=\"")? + "<w:jc w:val=\"".len();
        xml[at..].split('"').next().map(str::to_string)
    }

    /// The visible list marker and left indent (in twips) of the paragraph with `words`.
    fn list_paragraph(&self, words: &str) -> (bool, Option<u32>) {
        let index = self.paragraphs.iter().position(|text| text == words).unwrap_or_else(|| panic!("missing paragraph {words:?}: {:?}", self.paragraphs));
        let document = Document::parse(&self.document).unwrap();
        let paragraph = document.descendants().filter(|n| n.has_tag_name((W, "p"))).nth(index).unwrap();
        let Some(props) = child(paragraph, "pPr") else { return (false, None) };
        let indent = |props| child(props, "ind").and_then(|ind| val(ind, "left")).and_then(|width| width.parse().ok());
        let direct_indent = indent(props);
        let Some(num) = child(props, "numPr") else { return (false, direct_indent) };
        let id = child(num, "numId").and_then(|id| val(id, "val")).unwrap();
        if id == "0" {
            return (false, direct_indent);
        }
        let level = child(num, "ilvl").and_then(|level| val(level, "val")).unwrap_or("0");
        let numbering = self.file("word/numbering.xml");
        let numbering = Document::parse(&numbering).unwrap();
        let num = numbering.root_element().children().find(|n| n.has_tag_name((W, "num")) && val(*n, "numId") == Some(id)).unwrap();
        let abstract_id = child(num, "abstractNumId").and_then(|id| val(id, "val")).unwrap();
        let definition = numbering.root_element().children().find(|n| n.has_tag_name((W, "abstractNum")) && val(*n, "abstractNumId") == Some(abstract_id)).unwrap();
        let level = num
            .children()
            .find(|n| n.has_tag_name((W, "lvlOverride")) && val(*n, "ilvl") == Some(level))
            .and_then(|over| child(over, "lvl"))
            .or_else(|| definition.children().find(|n| n.has_tag_name((W, "lvl")) && val(*n, "ilvl") == Some(level)))
            .unwrap();
        // Pandoc writes continuation paragraphs with a space as the marker and the same indent as the list item.
        let visible = child(level, "lvlText").and_then(|text| val(text, "val")).is_some_and(|text| !text.trim().is_empty());
        (visible, direct_indent.or_else(|| child(level, "pPr").and_then(indent)))
    }

    fn listed(&self, words: &str) -> bool {
        self.list_paragraph(words).0
    }

    fn warned(&self, words: &str) -> usize {
        self.warnings.iter().filter(|w| w.contains(words)).count()
    }
}

/// The text of each paragraph of a `document.xml`, the entities of XML decoded.
fn paragraphs(xml: &str) -> Vec<String> {
    xml.split("</w:p>")
        .map(|p| {
            let (mut text, mut rest) = (String::new(), p);
            while let Some(i) = rest.find("<w:") {
                rest = &rest[i + 3..];
                if rest.starts_with("br") && rest[2..].starts_with([' ', '/', '>']) {
                    // a line break
                    text.push('\n');
                    continue;
                }
                if !rest.starts_with('t') || !rest[1..].starts_with(['>', ' ']) {
                    continue;
                }
                rest = &rest[1..];
                let Some(open) = rest.find('>') else { break };
                let body = &rest[open + 1..];
                let Some(close) = body.find("</w:t>") else { break };
                text.push_str(&body[..close]);
                rest = &body[close..];
            }
            text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
        })
        .collect()
}

/// A PNG file of `size` pixels square in `dir`.
fn put_png(dir: &Path, name: &str, size: u32) {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(size, size).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    std::fs::write(dir.join(name), bytes.into_inner()).unwrap();
}

/// The Word file of the note `text` in a vault with the pictures `a.png`, `b.png` and `c.png` (all different), or None without pandoc.
pub(super) fn made(tag: &str, text: &str) -> Option<Made> {
    let Some(pandoc) = crate::import::docx::locate("") else {
        eprintln!("skipping: pandoc is not installed here");
        return None;
    };
    let dir = test_dir::TestDir::new(tag);
    for (name, size) in [("a.png", 4), ("b.png", 5), ("c.png", 6)] {
        put_png(&dir, name, size);
    }
    std::fs::write(dir.join("N.md"), text).unwrap();
    let vault = Vault::open(&dir).unwrap();
    let job = Job::new(pandoc, &vault, Path::new("N.md"), text, None, false, true);
    let bytes = export(&job, &AtomicBool::new(false)).unwrap();
    let files = crate::unpack::read_zip_files(&bytes).unwrap();
    let document = files.iter().find(|(n, _)| n == "word/document.xml").map(|f| String::from_utf8_lossy(&f.1).into_owned()).unwrap();
    let mut warnings = job.warnings.clone();
    warnings.extend(job.web_warnings.lock().unwrap().iter().cloned());
    Some(Made { paragraphs: paragraphs(&document), document, files, warnings })
}

// spec: DOCX-028
#[test]
fn docx_028_the_filters_reader_is_the_reader_of_the_export() {
    let line = super::FILTER.lines().find(|l| l.starts_with("local READER = '")).expect("the filter names its reader");
    assert_eq!(line, format!("local READER = '{}'", super::READER));
}

// spec: DOCX-028
#[test]
fn docx_028_p_center_and_a_div_over_three_lines_keep_their_words_and_their_alignment() {
    let text = "before\n\n<p align=\"center\">Important words</p>\n\n<center>more words</center>\n\n<div align=\"right\">\n  three\n  lines\n  here\n</div>\n\nafter\n";
    let Some(m) = made("docx028-p", text) else { return };
    for words in ["before", "Important words", "more words", "three", "here", "after"] {
        assert!(m.has(words), "{words:?}: {:?}", m.paragraphs);
    }
    assert!(m.document.matches("<w:jc w:val=\"center\"/>").count() >= 2 && m.document.contains("<w:jc w:val=\"right\"/>"), "{}", m.document);
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
}

// spec: DOCX-028
#[test]
fn docx_028_a_table_is_lines_of_words_with_one_warning_a_heading_and_list_tags_keep_theirs() {
    let text = "# Top\n\n<table>\n  <tr><th>Name</th><th>Qty</th></tr>\n  <tr><td>Apple</td><td>3 &amp; more</td></tr>\n</table>\n\n<table><tr><td>Pear</td></tr></table>\n\n<h2>Sub heading</h2>\ntext under heading\n\n<ul>\n  <li>one</li>\n  <li>two\n    <ul><li>two a</li></ul>\n  </li>\n</ul>\n\n<ol><li>first</li><li>second</li></ol>\n";
    let Some(m) = made("docx028-table", text) else { return };
    for words in ["Name | Qty", "Apple | 3 & more", "Pear", "Sub heading", "text under heading", "one", "two a", "second"] {
        assert!(m.has(words), "{words:?}: {:?}", m.paragraphs);
    }
    assert!(m.document.matches("<w:numPr>").count() >= 5, "the items are list items");
    assert_eq!(m.warned("table"), 1, "{:?}", m.warnings);
}

// spec: DOCX-028
#[test]
fn docx_028_a_quote_over_several_lines_a_list_item_a_numbered_step_and_a_ten_list_keep_their_words() {
    let text = "> <p align=\"center\">\n> quoted words\n> </p>\n> more quote\n\n- <div>\n  item in list\n  </div>\n\n1. step one\n\n   <p>\n   second paragraph words\n   </p>\n\n10. ten\n    <div>\n    ten words\n    </div>\n\n<blockquote>\nsimple quote words\n</blockquote>\n";
    let Some(m) = made("docx028-quote", text) else { return };
    for words in ["quoted words", "more quote", "item in list", "step one", "second paragraph words", "ten words", "simple quote words"] {
        assert!(m.has(words), "{words:?}: {:?}", m.paragraphs);
    }
    assert_eq!(m.warned("layout"), 1, "the quote tag is a layout that is lost: {:?}", m.warnings);
}

// spec: DOCX-028
#[test]
fn docx_028_the_text_after_a_rule_after_a_heading_and_right_below_a_block_stays() {
    let text = "before\n\n---\n<div>\nafter rule words\n</div>\ndirectly below\n\n# H\n<section>\nafter heading words\n</section>\n";
    let Some(m) = made("docx028-after", text) else { return };
    for words in ["before", "after rule words", "directly below", "after heading words"] {
        assert!(m.has(words), "{words:?}: {:?}", m.paragraphs);
    }
}

// spec: DOCX-028
#[test]
fn docx_028_a_picture_in_each_syntax_inside_a_block_is_in_the_file_and_a_file_address_is_still_refused() {
    let text = "<div>\n![[a.png]] ![md](b.png) <img src=\"c.png\" width=\"300\">\nwords next to the pictures\n</div>\n";
    let Some(m) = made("docx028-pictures", text) else { return };
    assert_eq!(m.media(), 3, "{:?}", m.files.iter().map(|f| &f.0).collect::<Vec<_>>());
    assert!(m.has("words next to the pictures"), "{:?}", m.paragraphs);
    let other = test_dir::TestDir::new("docx028-loose");
    std::fs::write(other.join("loose.png"), b"x").unwrap();
    let address = crate::media::testdata::file_address(&other.join("loose.png"));
    let Some(m) = made("docx028-refused", &format!("<div>\n![x]({address}) kept words\n</div>\n")) else { return };
    assert_eq!(m.media(), 0);
    assert!(m.has("x kept words") && !m.document.contains("file:"), "{:?}", m.paragraphs);
}

// spec: DOCX-028
#[test]
fn docx_028_pre_is_a_code_block_script_style_and_comments_stay_out_and_entities_and_a_quoted_gt_are_read() {
    let text = "<pre>\nline <b>1</b> &lt;x&gt;\n    indented\n</pre>\n\n<script>\nalert('gone');\n</script>\n\n<style>\np { color: red }\n</style>\n\n<!-- hidden comment words -->\n\n<div title=\"a > b\">quoted gt words</div>\n\n<div>a &lt;script&gt; b &amp; c 3 < 4</div>\n";
    let Some(m) = made("docx028-pre", text) else { return };
    assert!(m.has("line 1 <x>") && m.has("indented"), "{:?}", m.paragraphs);
    assert!(m.has("quoted gt words") && m.has("a <script> b & c 3 < 4"), "{:?}", m.paragraphs);
    for gone in ["alert", "color", "hidden comment"] {
        assert!(!m.document.contains(gone), "{gone:?} is in the file");
    }
}

// spec: DOCX-028
#[test]
fn docx_028_a_comment_a_pre_a_script_and_a_style_that_are_never_closed_keep_the_text_after_them_with_a_warning() {
    let cases = [
        ("<!-- never closed\nwords after comment\n\nmore after\n", "words after comment"),
        ("<pre>\npre never closed\n\nafter the pre\n", "after the pre"),
        ("<script>\njs gone\n\ntext after script blank\n\nmore\n", "text after script blank"),
        ("<style>\ncss gone\n\ntext after style\n", "text after style"),
    ];
    for (n, (tail, words)) in cases.iter().enumerate() {
        let Some(m) = made(&format!("docx028-unclosed{n}"), &format!("start\n\n{tail}")) else { return };
        assert!(m.has("start") && m.has(words), "{words:?}: {:?}", m.paragraphs);
        assert!(!m.document.contains("js gone") && !m.document.contains("css gone"), "script and style stay out");
        // (an unclosed `<!--` is also told by the pass that takes the comments out, EDIT-154: that is a warning of its own)
        assert_eq!(m.warned("is never closed: the text after it"), 1, "{:?}", m.warnings);
    }
}

// spec: DOCX-028
#[test]
fn docx_028_a_frame_a_video_and_an_object_load_nothing_a_web_address_is_a_link_and_the_text_inside_stays() {
    let text = "<iframe src=\"https://example.com/embed\" title=\"Video\"></iframe>\n\n<div>\n<video src=\"//cdn.example.com/v.mp4\">fallback words</video>\n<object data=\"file:///etc/passwd\">object words</object>\n</div>\n";
    let Some(m) = made("docx028-media", text) else { return };
    assert!(m.has("Video") && m.has("fallback words") && m.has("object words"), "{:?}", m.paragraphs);
    let rels = m.file("word/_rels/document.xml.rels");
    assert!(rels.contains("Target=\"https://example.com/embed\"") && rels.contains("Target=\"https://cdn.example.com/v.mp4\""), "{rels}");
    assert!(!rels.contains("file:") && !m.document.contains("file:"), "no local address");
    assert_eq!(m.media(), 0);
    assert_eq!(m.warned("not in the Word file"), 1, "{:?}", m.warnings);
}

// spec: DOCX-028
#[test]
fn docx_028_a_footnote_and_a_reference_inside_a_block_get_their_definitions_and_an_unknown_one_is_a_warning() {
    let text = "<div>\nFootnote here[^1] and a [ref link][r] and [^2].\n</div>\n\n[^1]: The first note\n    with two lines.\n\n[r]: https://example.org/ref\n";
    let Some(m) = made("docx028-notes", text) else { return };
    assert!(m.has("Footnote here") && m.has("ref link"), "{:?}", m.paragraphs);
    assert!(m.file("word/footnotes.xml").contains("The first note"), "the text of the footnote is in the file");
    assert!(m.file("word/_rels/document.xml.rels").contains("Target=\"https://example.org/ref\""));
    assert_eq!(m.warned("no definition"), 1, "{:?}", m.warnings);
}

// spec: DOCX-028
#[test]
fn docx_028_shales_own_lines_are_not_touched_and_inline_script_text_stays_out() {
    let text = "<div align=\"center\">\n\ncentered by shale\n\n</div>\n\n<div style=\"page-break-after: always\"></div>\n\nafter break\n\nInline: a <b>bold</b> x <script>alert(1)</script> y <a href=\"https://x.example\">anchor</a> z\n";
    let Some(m) = made("docx028-own", text) else { return };
    assert!(m.has("centered by shale") && m.has("after break") && m.has("Inline: a bold x  y anchor z"), "{:?}", m.paragraphs);
    assert!(m.document.contains("<w:jc w:val=\"center\"/>") && m.document.contains("w:type=\"page\""), "{}", m.document);
    assert!(!m.document.contains("alert"));
    assert!(m.file("word/_rels/document.xml.rels").contains("Target=\"https://x.example\""), "the inline link");
}

// spec: DOCX-028
#[test]
fn docx_028_hostile_tags_end_and_lose_no_text() {
    // The scan goes from the left once and remembers what it looked for to the end of the text and did not find (a closing quote,
    // `-->`, `</script`): such text is read in time that grows in step with its size, not with its square. A test of the time would hang
    // on the load of the machine, so this one only needs the export to end with the words in place.
    let hostile = format!("<div>\nbefore {} {} {} after\n", "<a \"x ".repeat(3000), "a<!-- ".repeat(3000), "< a <b <".repeat(3000));
    let Some(m) = made("docx028-hostile", &hostile) else { return };
    assert!(m.has("before") && m.has("after"), "{:?}", m.paragraphs.iter().map(|p| p.len()).collect::<Vec<_>>());
}

// spec: DOCX-028
#[test]
fn docx_028_a_footnote_keeps_all_its_paragraphs_lazy_lines_and_the_footnotes_it_uses_and_one_in_a_fence_is_no_definition() {
    let text = "<p>word[^1] and lazy[^3] and chain[^4]</p>\n\n[^1]: first para\n\n    second para\n\n[^3]: first line\nlazy line\n\n[^4]: uses [^5] inside\n\n[^5]: inner note\n\n```\n[^6]: in a fence\n```\n\nafter\n";
    let Some(m) = made("docx028-notes2", text) else { return };
    let notes = m.file("word/footnotes.xml");
    for words in ["first para", "second para", "first line", "lazy line", "uses (inner note) inside"] {
        assert!(notes.contains(words), "{words:?} is in the footnotes");
    }
    assert!(m.has("[^6]: in a fence") && m.has("after"), "{:?}", m.paragraphs);
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
}

// spec: DOCX-028
#[test]
fn docx_028_a_frame_a_video_and_a_picture_tag_inside_a_paragraph_a_heading_or_a_cell_are_links_or_a_warning() {
    let text = "a <iframe src=\"https://e.com/x\"></iframe> b <video src=\"https://e.com/v.mp4\">inner</video> c\n\na <img src=x.png> b\n\n# Head <iframe src=\"https://e.com/h\"></iframe> end\n\n| a | b |\n| - | - |\n| <video src=\"https://e.com/c.mp4\">cell</video> | y |\n";
    let Some(m) = made("docx028-inline-media", text) else { return };
    assert!(m.has("inner c") && m.has("a  b") && m.has("Head") && m.has("cell"), "{:?}", m.paragraphs);
    let rels = m.file("word/_rels/document.xml.rels");
    for link in ["https://e.com/x", "https://e.com/v.mp4", "https://e.com/h", "https://e.com/c.mp4"] {
        assert!(rels.contains(&format!("Target=\"{link}\"")), "{link}: {rels}");
    }
    assert_eq!(m.media(), 0);
    assert_eq!(m.warned("not in the Word file"), 1, "{:?}", m.warnings);
}

// spec: DOCX-028
#[test]
fn docx_028_code_spans_and_fenced_code_inside_a_block_are_text_and_an_unclosed_tick_is_text_too() {
    let text = "<div>use `<div>` and `<iframe>` and `<!-- x -->` here and ``double ` tick <b>`` end</div>\n\n<div>\n```\n<p>keep</p> <script>k</script>\n```\nand after fence\n</div>\n\n<div>unclosed `tick <b>bold</b> is text</div>\n";
    let Some(m) = made("docx028-code", text) else { return };
    for words in ["use <div> and <iframe> and <!-- x --> here and double ` tick <b> end", "<p>keep</p> <script>k</script>", "and after fence", "unclosed `tick bold is text"] {
        assert!(m.has(words), "{words:?}: {:?}", m.paragraphs);
    }
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
}

// spec: DOCX-028
#[test]
fn docx_028_list_items_with_paragraphs_an_aligned_paragraph_a_pre_a_nested_list_and_many_items_stay_a_list() {
    let text = "<ul><li><p>one</p><p>one b</p></li><li><p>two</p></li></ul>\n\n<ul>\n  <li><p align=\"center\">aligned in item</p></li>\n  <li><pre>code in item\n  second</pre></li>\n  <li>outer\n    <ol><li>nested ordered</li><li>nested two</li></ol>\n  </li>\n</ul>\n\n<ol>\n<li>i1</li><li>i2</li><li>i3</li><li>i4</li><li>i5</li><li>i6</li><li>i7</li><li>i8</li><li>i9</li><li>i10</li><li>i11</li>\n</ol>\n\nafter list\n";
    let Some(m) = made("docx028-items", text) else { return };
    // The continuation has the first paragraph's indent and no visible marker.
    let (_, item_indent) = m.list_paragraph("one");
    assert!(item_indent.is_some_and(|width| width > 0), "{}", m.document);
    assert_eq!(m.list_paragraph("one b"), (false, item_indent), "{}", m.document);
    for words in ["one", "two", "aligned in item", "code in item\n  second", "outer", "nested ordered", "nested two", "i1", "i9", "i10", "i11"] {
        assert!(m.listed(words), "{words:?} is a list item: {:?}", m.paragraphs);
    }
    let outer_indent = m.list_paragraph("outer").1.unwrap();
    assert!(m.list_paragraph("nested ordered").1.is_some_and(|width| width > outer_indent), "{}", m.document);
    assert_eq!(m.list_paragraph("after list"), (false, None));
    assert!(m.document.contains("<w:jc w:val=\"center\"/>"), "the aligned paragraph of the item");
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
}

// spec: DOCX-028
#[test]
fn docx_028_an_alignment_that_a_blank_line_ends_is_the_warning_layout_and_shales_own_wrapper_lines_are_not() {
    let cases = ["<center>\n\nfirst\n\nsecond\n\n</center>\n", "<div align=\"center\">\nfirst\n\nsecond\n\nthird\n</div>\n", "<p align=\"center\">\nfirst\n\nsecond\n</p>\n"];
    for (n, text) in cases.iter().enumerate() {
        let Some(m) = made(&format!("docx028-align{n}"), text) else { return };
        assert!(m.has("first") && m.has("second"), "{:?}", m.paragraphs);
        assert_eq!(m.warned("Some layout"), 1, "case {n}: {:?}", m.warnings);
    }
    let own = "<div align=\"center\">\n\nshale own\n\n</div>\n\n<p align=\"right\">fine</p>\n";
    let Some(m) = made("docx028-align-own", own) else { return };
    assert!(m.document.contains("<w:jc w:val=\"center\"/>") && m.document.contains("<w:jc w:val=\"right\"/>"));
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
}

// spec: DOCX-028
#[test]
fn docx_028_when_the_filter_cannot_write_a_warning_it_stops_instead_of_losing_it() {
    let Some(pandoc) = crate::import::docx::locate("") else {
        eprintln!("skipping: pandoc is not installed here");
        return;
    };
    // a folder where the file of the warnings should be: it cannot be opened for writing
    let dir = test_dir::TestDir::new("docx028-nowarnings");
    std::fs::create_dir(dir.join(super::html_warnings::FILE)).unwrap();
    std::fs::write(dir.join("filter.lua"), super::FILTER).unwrap();
    std::fs::write(dir.join("note.md"), "<table><tr><td>x</td></tr></table>\n").unwrap();
    let run = std::process::Command::new(pandoc).current_dir(&dir).args(["note.md", "-f", super::READER, "-t", "native", "--lua-filter=filter.lua", "-o", "out.native"]).output().unwrap();
    assert!(!run.status.success(), "the filter stops");
    assert!(String::from_utf8_lossy(&run.stderr).contains("cannot be written"), "{}", String::from_utf8_lossy(&run.stderr));
}

// spec: DOCX-028
#[test]
fn docx_028_a_br_is_a_line_break_between_words_nothing_at_the_end_of_a_paragraph_and_never_a_backslash() {
    let text = "<p>a<br>\nb<br>c<br></p>\n\n<p>d<br><br>\ne</p>\n\n<ul><li>x<br>\ny</li></ul>\n\n<h2>h<br>\ni</h2>\n\n<p><br></p>\n\nafter br\n\n<p>before block<br><p>block words</p></p>\n\n<p>z<br>`code`<br><b>bold</b><br>![](a.png)<br>![](b.png)<br>[l1](https://e.com/1)<br>[l2](https://e.com/2)</p>\n\n<p>Steps:<br>\n- first<br>1. second<br># third<br>> fourth</p>\n";
    let Some(m) = made("docx028-br", text) else { return };
    for (words, shown) in [
        ("a", "a\nb\nc"),
        ("d", "d\n\ne"),
        ("x", "x\ny"),
        ("h", "h i"),
        ("after br", "after br"),
        ("before", "before block"),
        ("block words", "block words"),
        ("z", "z\ncode\nbold\n\n\nl1\nl2"),
        ("Steps", "Steps:\n- first\n1. second\n# third\n> fourth"),
    ] {
        assert!(m.paragraphs.iter().any(|p| p == shown), "{words:?} as {shown:?}: {:?}", m.paragraphs);
    }
    assert!(m.paragraphs.iter().all(|p| !p.contains('\\')), "no backslash is text: {:?}", m.paragraphs);
    assert!(m.document.matches("<w:br").count() >= 8, "the breaks are in the file");
    assert!(m.listed("x\ny"), "the second line stays in the item");
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
}

// spec: DOCX-028
#[test]
fn docx_028_a_block_with_its_own_alignment_inside_a_wrapper_gives_the_outer_alignment_back_and_an_unclosed_wrapper_is_a_warning() {
    let html = "<div align=\"center\">\n\none\n\n<p align=\"right\">r</p>\n\ntwo\n\n</div>\n\nthree\n";
    let Some(m) = made("docx028-nested", html) else { return };
    let seen: Vec<Option<String>> = ["one", "r", "two", "three"].iter().map(|w| m.aligned(w)).collect();
    assert_eq!(seen, vec![Some("center".into()), Some("right".into()), Some("center".into()), None], "{seen:?}");
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    // the same with wrapper lines only, and one that is never closed
    let wrappers = "<div align=\"center\">\n\none\n\n<div align=\"right\">\n\nr\n\n</div>\n\ntwo\n\n</div>\n\nthree\n\n<div align=\"left\">\n\nnever closed\n";
    let Some(m) = made("docx028-nested2", wrappers) else { return };
    let seen: Vec<Option<String>> = ["one", "r", "two", "three", "never closed"].iter().map(|w| m.aligned(w)).collect();
    assert_eq!(seen, vec![Some("center".into()), Some("right".into()), Some("center".into()), None, None], "{seen:?}");
    assert_eq!(m.warned("Some layout"), 1, "{:?}", m.warnings);
}

// spec: EDIT-320
#[test]
fn edit_320_the_word_text_has_the_footnotes_of_an_embedded_note_under_labels_of_their_own() {
    let host = "host[^1]\n\n![[E]]\n\n[^1]: words of the host\n";
    let dir = test_dir::TestDir::new("docx-embed-320");
    std::fs::write(dir.join("E.md"), "embedded[^1] and [^1] again[^2]\n\n[^1]: words of E[^2]\n\n[^2]: inner of E\n").unwrap();
    std::fs::write(dir.join("N.md"), host).unwrap();
    let vault = Vault::open(&dir).unwrap();
    let job = Job::new(std::path::PathBuf::from("pandoc"), &vault, Path::new("N.md"), host, None, false, true);
    assert!(job.text.contains("host[^1]") && job.text.contains("\n[^1]: words of the host"), "{}", job.text);
    assert!(job.text.contains("[^shale-embed-1-1]: words of E (inner of E)"), "the inner footnote is written into it with the new labels: {}", job.text);
    assert!(!job.warnings.iter().any(|w| w.contains("shale-embed")), "{:?}", job.warnings);
}

// spec: EDIT-319
#[test]
fn edit_319_the_word_export_names_a_definition_that_nothing_uses_and_leaves_it_out() {
    let text = "a[^1]\n\n[^1]: used\n\n[^9]: SECRETWORDS\n";
    let dir = test_dir::TestDir::new("docx-unused-319");
    std::fs::write(dir.join("N.md"), text).unwrap();
    let vault = Vault::open(&dir).unwrap();
    let job = Job::new(std::path::PathBuf::from("pandoc"), &vault, Path::new("N.md"), text, None, false, true);
    assert!(job.warnings.contains(&"“N.md”: footnote “9” (line 5) is not used and is left out".to_string()), "{:?}", job.warnings);
    assert!(job.warnings.iter().all(|w| !w.contains("SECRETWORDS")), "{:?}", job.warnings);
    // the next export does not carry it
    let again = Job::new(std::path::PathBuf::from("pandoc"), &vault, Path::new("N.md"), "plain\n", None, false, true);
    assert!(again.warnings.is_empty(), "{:?}", again.warnings);
}
