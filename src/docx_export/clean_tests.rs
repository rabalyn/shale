//! What the template and the finished Word file may carry (DOCX-007, DOCX-023, SEC-094): small packages built here, no pandoc.

use super::finish::finish;
use super::look::PrintLook;
use super::package::Package;
use super::reference::from_original;
use crate::import::docx_look::zip_bytes;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const RELS_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn zip(parts: &[(&str, String)]) -> Vec<u8> {
    let files: Vec<(String, Vec<u8>)> = parts.iter().map(|(n, c)| (n.to_string(), c.clone().into_bytes())).collect();
    zip_bytes(&files, false).unwrap()
}

fn rels(items: &[String]) -> String {
    format!("<Relationships xmlns=\"{RELS_NS}\">{}</Relationships>", items.concat())
}

fn rel(id: &str, ty: &str, target: &str, external: bool) -> String {
    format!("<Relationship Id=\"{id}\" Type=\"{ty}\" Target=\"{target}\"{}/>", if external { " TargetMode=\"External\"" } else { "" })
}

fn styles(body: &str) -> String {
    format!("<w:styles xmlns:w=\"{W}\">{body}</w:styles>")
}

fn text_of(bytes: &[u8], name: &str) -> String {
    Package::read(bytes).unwrap().text(name).unwrap().to_string()
}

fn names_of(bytes: &[u8]) -> Vec<String> {
    Package::read(bytes).unwrap().names().map(String::from).collect()
}

fn field(instr: &str, result: &str) -> String {
    format!("<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> {instr} </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>{result}</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>")
}

// spec: DOCX-007, SEC-094
#[test]
fn sec_094_the_template_keeps_what_styles_and_drops_remote_templates_external_relationships_fields_and_macros() {
    let normal = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>";
    let content_types =
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Override PartName=\"/word/styles.xml\" ContentType=\"a\"/><Override PartName=\"/word/vbaProject.bin\" ContentType=\"b\"/></Types>".to_string();
    let document = format!(
        "<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:body><w:p><w:r><w:t>SECRET BODY</w:t></w:r></w:p><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId7\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr></w:body></w:document>"
    );
    let settings = format!("<w:settings xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:zoom w:percent=\"100\"/><w:attachedTemplate r:id=\"rId9\"/></w:settings>");
    let header = format!("<w:hdr xmlns:w=\"{W}\"><w:p>{}</w:p><w:p>{}</w:p></w:hdr>", field("INCLUDEPICTURE \"http://127.0.0.1:9/p.png\"", "pic"), field("PAGE", "1"));
    let original = zip(&[
        ("[Content_Types].xml", content_types),
        ("_rels/.rels", rels(&[rel("rId1", &format!("{REL}/officeDocument"), "word/document.xml", false), rel("rId2", &format!("{REL}/hyperlink"), "http://example.org/", true)])),
        ("word/document.xml", document),
        (
            "word/_rels/document.xml.rels",
            rels(&[
                rel("rId1", &format!("{REL}/styles"), "styles.xml", false),
                rel("rId2", &format!("{REL}/settings"), "settings.xml", false),
                rel("rId3", &format!("{REL}/hyperlink"), "\\\\\\\\host\\\\share", true),
                rel("rId4", &format!("{REL}/oleObject"), "http://127.0.0.1:9/o.bin", true),
                rel("rId5", &format!("{REL}/image"), "http://127.0.0.1:9/i.png", true),
                rel("rId6", "http://schemas.microsoft.com/office/2006/relationships/vbaProject", "vbaProject.bin", false),
                rel("rId7", &format!("{REL}/header"), "header1.xml", false),
                rel("rId8", &format!("{REL}/footnotes"), "footnotes.xml", false),
            ]),
        ),
        ("word/styles.xml", styles(normal)),
        ("word/settings.xml", settings),
        ("word/_rels/settings.xml.rels", rels(&[rel("rId9", &format!("{REL}/attachedTemplate"), "http://127.0.0.1:9/t.dotm", true)])),
        ("word/header1.xml", header),
        ("word/vbaProject.bin", "MACRO".to_string()),
        ("word/embeddings/o.bin", "OLE".to_string()),
        ("word/footnotes.xml", format!("<w:footnotes xmlns:w=\"{W}\"/>")),
        ("docProps/custom.xml", "<Properties/>".to_string()),
    ]);
    let default = zip(&[("[Content_Types].xml", "<Types/>".to_string()), ("word/styles.xml", styles("<w:style w:type=\"paragraph\" w:styleId=\"BodyText\"><w:name w:val=\"Body Text\"/></w:style>"))]);
    let made = from_original(&original, &default).unwrap();
    let names = names_of(&made);
    for gone in ["word/vbaProject.bin", "word/embeddings/o.bin", "word/footnotes.xml", "docProps/custom.xml"] {
        assert!(!names.iter().any(|n| n == gone), "{gone} is not in the template: {names:?}");
    }
    for kept in ["[Content_Types].xml", "word/document.xml", "word/styles.xml", "word/settings.xml", "word/header1.xml"] {
        assert!(names.iter().any(|n| n == kept), "{kept} stays: {names:?}");
    }
    let styles = text_of(&made, "word/styles.xml");
    assert!(styles.contains("w:styleId=\"Normal\"") && styles.contains("w:styleId=\"BodyText\""), "the styles of the original, pandoc's merged in: {styles}");
    let settings = text_of(&made, "word/settings.xml");
    assert!(!settings.contains("attachedTemplate") && settings.contains("w:zoom"), "{settings}");
    let document = text_of(&made, "word/document.xml");
    assert!(!document.contains("SECRET BODY") && document.contains("w:pgSz") && document.contains("w:headerReference"), "only the section: {document}");
    crate::xml_limits::parse(&document).unwrap();
    for name in ["_rels/.rels", "word/_rels/document.xml.rels", "word/_rels/settings.xml.rels"] {
        let r = text_of(&made, name);
        for bad in ["TargetMode", "127.0.0.1", "example.org", "host", "oleObject", "vbaProject", "attachedTemplate", "footnotes"] {
            assert!(!r.contains(bad), "{name} has {bad}: {r}");
        }
    }
    let r = text_of(&made, "word/_rels/document.xml.rels");
    assert!(r.contains("styles.xml") && r.contains("settings.xml") && r.contains("header1.xml"), "the relationships of what stays: {r}");
    let header = text_of(&made, "word/header1.xml");
    assert!(!header.contains("INCLUDEPICTURE") && header.contains(" PAGE ") && header.contains("<w:t>pic</w:t>"), "a field that fetches is inert, a page number stays: {header}");
    assert!(!text_of(&made, "[Content_Types].xml").contains("vbaProject"), "no entry for a part that is gone");
}

// spec: DOCX-023, SEC-094
#[test]
fn sec_094_the_finished_file_keeps_web_and_mail_links_and_loses_other_external_relationships_objects_and_fields() {
    let document = format!(
        "<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:body>\
         <w:p><w:hyperlink r:id=\"rId1\"><w:r><w:t>web</w:t></w:r></w:hyperlink><w:hyperlink r:id=\"rId2\"><w:r><w:t>mail</w:t></w:r></w:hyperlink>\
         <w:hyperlink r:id=\"rId3\"><w:r><w:t>unc</w:t></w:r></w:hyperlink><w:hyperlink r:id=\"rId4\"><w:r><w:t>file</w:t></w:r></w:hyperlink></w:p>\
         <w:p><w:fldSimple w:instr=\" INCLUDETEXT &quot;x&quot; \"><w:r><w:t>text</w:t></w:r></w:fldSimple><w:fldSimple w:instr=\" PAGE \"><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p>\
         <w:p>{split}{toc}</w:p>\
         <w:p><w:r><w:object><w:OLE/></w:object></w:r><w:r><w:t>after object</w:t></w:r></w:p>\
         <w:p><w:altChunk r:id=\"rId5\"/><w:r><w:drawing><a:blip xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" r:link=\"rId6\"/></w:drawing></w:r></w:p>\
         <w:p>{open}</w:p>\
         <w:sectPr/></w:body></w:document>",
        split = "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText>INCLUDE</w:instrText></w:r><w:r><w:instrText>PICTURE \"http://127.0.0.1:9/a.png\"</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>split</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r>",
        toc = field("TOC \\o \"1-3\" \\h", "contents"),
        open = "<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> INCLUDETEXT \"http://127.0.0.1:9/b\" </w:instrText></w:r>",
    );
    let doc_rels = rels(&[
        rel("rId1", &format!("{REL}/hyperlink"), "https://example.org/a", true),
        rel("rId2", &format!("{REL}/hyperlink"), "mailto:a@example.org", true),
        rel("rId3", &format!("{REL}/hyperlink"), "\\\\\\\\host\\\\share\\\\f", true),
        rel("rId4", &format!("{REL}/hyperlink"), "file:///etc/passwd", true),
        rel("rId5", &format!("{REL}/aFChunk"), "chunk.html", false),
        rel("rId6", &format!("{REL}/image"), "http://127.0.0.1:9/i.png", true),
        rel("rId7", &format!("{REL}/styles"), "styles.xml", false),
        rel("rId8", "http://schemas.microsoft.com/office/2006/relationships/vbaProject", "vbaProject.bin", false),
    ]);
    let settings = format!("<w:settings xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:attachedTemplate r:id=\"rId1\"/><w:zoom w:percent=\"100\"/></w:settings>");
    let docx = zip(&[
        (
            "[Content_Types].xml",
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Override PartName=\"/word/chunk.html\" ContentType=\"c\"/><Override PartName=\"/word/styles.xml\" ContentType=\"s\"/></Types>".to_string(),
        ),
        ("word/document.xml", document),
        ("word/styles.xml", styles("")),
        ("word/settings.xml", settings),
        ("word/_rels/document.xml.rels", doc_rels),
        ("word/_rels/settings.xml.rels", rels(&[rel("rId1", &format!("{REL}/attachedTemplate"), "http://127.0.0.1:9/t.dotm", true)])),
        ("word/chunk.html", "<script>x</script>".to_string()),
        ("word/vbaProject.bin", "MACRO".to_string()),
        ("customUI/customUI.xml", "<ui/>".to_string()),
    ]);
    let made = finish(&docx, &PrintLook::default()).unwrap();
    let r = text_of(&made, "word/_rels/document.xml.rels");
    assert!(r.contains("https://example.org/a") && r.contains("mailto:a@example.org") && r.contains("styles.xml"), "{r}");
    for bad in ["host", "file:///", "aFChunk", "127.0.0.1", "vbaProject"] {
        assert!(!r.contains(bad), "{bad} is still related: {r}");
    }
    let names = names_of(&made);
    for gone in ["word/chunk.html", "word/vbaProject.bin", "customUI/customUI.xml"] {
        assert!(!names.iter().any(|n| n == gone), "{gone}: {names:?}");
    }
    assert!(!text_of(&made, "word/_rels/settings.xml.rels").contains("127.0.0.1") && !text_of(&made, "word/settings.xml").contains("attachedTemplate"));
    assert!(!text_of(&made, "[Content_Types].xml").contains("chunk.html"));
    let d = text_of(&made, "word/document.xml");
    crate::xml_limits::parse(&d).unwrap();
    assert_eq!(d.matches("<w:hyperlink ").count(), 2, "the web and the mail link stay links: {d}");
    for text in ["web", "mail", "unc", "file", "text", "split", "contents", "after object"] {
        assert!(d.contains(&format!("<w:t>{text}</w:t>")), "{text} is still read: {d}");
    }
    for bad in ["INCLUDETEXT", "INCLUDE<", "PICTURE", "<w:object", "altChunk", "r:link", "127.0.0.1"] {
        assert!(!d.contains(bad), "{bad} is still in the document: {d}");
    }
    assert!(d.contains("w:instr=\" PAGE \"") && d.contains("TOC \\o"), "a page number and a table of contents stay: {d}");
}

// spec: DOCX-009
#[test]
fn docx_009_the_finished_file_has_no_custom_properties_and_no_address_of_a_picture_on_this_computer() {
    let picture = |descr: &str| format!("<w:r><w:drawing><pic:cNvPr xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\" descr=\"{descr}\" id=\"1\" name=\"Picture\"/></w:drawing></w:r>");
    let document = format!("<w:document xmlns:w=\"{W}\"><w:body><w:p>{}{}</w:p><w:sectPr/></w:body></w:document>", picture("file:///run/x/shale-tex-1/diagram%20a.png"), picture("sub/own.png"));
    let footnotes = format!("<w:footnotes xmlns:w=\"{W}\"><w:footnote><w:p>{}</w:p></w:footnote></w:footnotes>", picture("file:///C:/Temp/shale/note.png"));
    let content_types =
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Override PartName=\"/docProps/custom.xml\" ContentType=\"c\"/><Override PartName=\"/docProps/core.xml\" ContentType=\"k\"/></Types>".to_string();
    let docx = zip(&[
        ("[Content_Types].xml", content_types),
        (
            "_rels/.rels",
            rels(&[
                rel("rId1", &format!("{REL}/officeDocument"), "word/document.xml", false),
                rel("rId3", "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties", "docProps/core.xml", false),
                rel("rId5", &format!("{REL}/custom-properties"), "docProps/custom.xml", false),
            ]),
        ),
        ("word/document.xml", document),
        ("word/footnotes.xml", footnotes),
        ("word/styles.xml", styles("")),
        ("docProps/core.xml", "<coreProperties/>".to_string()),
        ("docProps/custom.xml", "<Properties>shale-thesis</Properties>".to_string()),
    ]);
    let made = finish(&docx, &PrintLook::default()).unwrap();
    let names = names_of(&made);
    assert!(!names.iter().any(|n| n == "docProps/custom.xml"), "{names:?}");
    assert!(names.iter().any(|n| n == "docProps/core.xml"), "{names:?}");
    let r = text_of(&made, "_rels/.rels");
    assert!(!r.contains("custom.xml") && r.contains("docProps/core.xml") && r.contains("word/document.xml"), "{r}");
    let types = text_of(&made, "[Content_Types].xml");
    assert!(!types.contains("custom.xml") && types.contains("/docProps/core.xml"), "{types}");
    let d = text_of(&made, "word/document.xml");
    assert!(d.contains("descr=\"diagram%20a.png\"") && d.contains("descr=\"sub/own.png\"") && !d.contains("file:"), "{d}");
    let f = text_of(&made, "word/footnotes.xml");
    assert!(f.contains("descr=\"note.png\"") && !f.contains("file:"), "{f}");
}
