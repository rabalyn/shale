//! What a Word file may carry out of the export (DOCX-023, SEC-094). The template of a note (its original Word file) and
//! the file pandoc makes of it are packages that Word opens: a relationship to a remote template or object, a field
//! that fetches a picture or a file, an embedded object or macro would run or fetch when the recipient opens the file.
//! [`styling_only`] cuts the template down to what pandoc needs for styling; [`clean`] runs on the finished file too.

use super::package::Package;
use crate::import::docx_look::{apply, is_w, val, Edit, W};
use roxmltree::Node;
use std::collections::{HashMap, HashSet};

/// The namespace of `r:` (`r:embed`, `r:id`, `r:link`): the attributes that name a relationship.
const RELATIONSHIPS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The fields that stay (the first word of their instruction, any case).
const FIELDS: [&str; 5] = ["PAGE", "NUMPAGES", "TOC", "PAGEREF", "REF"];

/// Elements that go whatever their namespace: embedded objects and controls.
const GONE_ANY: [&str; 4] = ["OLEObject", "oleObj", "ocx", "activeX"];

/// Elements of `w:` that go: a remote template, a sub document, an imported chunk, an object, a control, a mail merge
/// with its data source, a frame set.
const GONE_W: [&str; 8] = ["attachedTemplate", "subDocument", "altChunk", "object", "control", "mailMerge", "frameset", "frame"];

/// Parts that never stay: macros, the user interface of a macro, embedded objects and controls, imported chunks, and the
/// custom properties, where pandoc writes what Shale hands it with `-M`, paths of this computer among them (DOCX-009).
const GONE_PARTS: [&str; 7] = ["word/embeddings/", "word/activeX/", "customUI/", "word/vbaProject", "word/vbaData", "word/afchunk", "docProps/custom.xml"];

/// The relationship types (their last word, lower case) that never stay, external or not.
const GONE_TYPES: [&str; 13] = ["custom-properties", "attachedtemplate", "subdocument", "oleobject", "frame", "afchunk", "vbaproject", "vbaprojectsignature", "vbadata", "keymapcustomizations", "control", "activexcontrolbinary", "package"];

/// A relationship's target as the name of the part in the zip: relative to the folder of the part the relationships are of.
pub(super) fn target_name(rels: &str, target: &str) -> String {
    // `word/_rels/document.xml.rels` names parts relative to `word/`
    let mut parts: Vec<&str> = if target.starts_with('/') { vec![] } else { rels.rsplit_once("/_rels/").map_or(vec![], |(dir, _)| dir.split('/').collect()) };
    for p in target.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// The part the relationships in `rels` belong to, `word/document.xml` for `word/_rels/document.xml.rels`.
pub(super) fn partner_of(rels: &str) -> Option<String> {
    rels.rsplit_once("/_rels/").map(|(dir, name)| format!("{dir}/{}", name.trim_end_matches(".rels")))
}

fn gone_type(ty: &str) -> bool {
    let lower = ty.to_ascii_lowercase();
    GONE_TYPES.contains(&lower.rsplit('/').next().unwrap_or("")) || lower.contains("/ui/extensibility")
}

/// Whether a relationship stays. An external one stays only as a hyperlink to a web or mail address (`links`, the
/// finished file; the template keeps none); an internal one only if its part is there (`names`, when given).
fn stays(r: Node, rels: &str, links: bool, names: Option<&HashSet<String>>) -> bool {
    let ty = r.attribute("Type").unwrap_or("");
    if gone_type(ty) {
        return false;
    }
    let target = r.attribute("Target").unwrap_or("");
    if r.attribute("TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External")) {
        let lower = target.trim().to_ascii_lowercase();
        return links && ty.to_ascii_lowercase().ends_with("/hyperlink") && ["http://", "https://", "mailto:", "tel:"].iter().any(|p| lower.starts_with(p));
    }
    names.is_none_or(|n| n.contains(&target_name(rels, target)))
}

/// What [`clean_relationships`] left out: for each file of relationships the ids that went, and the parts that those named.
#[derive(Default)]
struct Removed {
    ids: HashMap<String, HashSet<String>>,
    parts: HashSet<String>,
}

/// Leave the relationships out that do not stay (see [`stays`]). `Err` names the part that cannot be read.
fn clean_relationships(file: &mut Package, links: bool, only_present: bool) -> Result<Removed, String> {
    let all: HashSet<String> = file.names().map(String::from).collect();
    let mut removed = Removed::default();
    for rels in all.iter().filter(|n| n.ends_with(".rels")) {
        let text = file.text(rels)?.to_string();
        let doc = crate::xml_limits::parse(&text).map_err(|e| format!("{rels} cannot be read: {e}"))?;
        let mut edits = Vec::new();
        let mut ids = HashSet::new();
        for r in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "Relationship") {
            if stays(r, rels, links, only_present.then_some(&all)) {
                continue;
            }
            ids.extend(r.attribute("Id").map(String::from));
            if r.attribute("TargetMode").is_none_or(|m| !m.eq_ignore_ascii_case("External")) {
                removed.parts.insert(target_name(rels, r.attribute("Target").unwrap_or("")));
            }
            edits.push(Edit { start: r.range().start, end: r.range().end, with: String::new() });
        }
        if let Some(text) = apply(&text, edits) {
            file.set(rels, text);
            removed.ids.insert(rels.clone(), ids);
        }
    }
    Ok(removed)
}

/// The edits that take the element `n` out of its parent and leave its children where they were.
fn unwrap(n: Node) -> Vec<Edit> {
    let gone = |start, end| Edit { start, end, with: String::new() };
    match (n.first_child(), n.last_child()) {
        (Some(first), Some(last)) => vec![gone(n.range().start, first.range().start), gone(last.range().end, n.range().end)],
        _ => vec![gone(n.range().start, n.range().end)],
    }
}

/// Whether the instruction of a field is one that stays: its first word is one of [`FIELDS`] (or there is none).
fn field_stays(instr: &str) -> bool {
    instr.split_whitespace().next().is_none_or(|w| FIELDS.contains(&w.to_ascii_uppercase().as_str()))
}

/// A complex field being read: the text of its instruction and where that text is.
#[derive(Default)]
struct Field {
    instr: String,
    places: Vec<std::ops::Range<usize>>,
    in_result: bool,
}

impl Field {
    /// A field that does not stay keeps its shape and its result, but its instruction is an empty `QUOTE`.
    fn edits(self, edits: &mut Vec<Edit>) {
        if field_stays(&self.instr) {
            return;
        }
        for (i, r) in self.places.into_iter().enumerate() {
            edits.push(Edit { start: r.start, end: r.end, with: if i == 0 { " QUOTE \"\" ".to_string() } else { String::new() } });
        }
    }
}

/// The edits of one part: what does not stay is taken out. `gone`: the ids of the relationships of this part that were left out.
fn part_edits(doc: &roxmltree::Document, gone: Option<&HashSet<String>>) -> Vec<Edit> {
    let mut edits = Vec::new();
    let mut fields: Vec<Field> = Vec::new();
    for n in doc.descendants().filter(|n| n.is_element()) {
        let local = n.tag_name().name();
        let in_w = n.tag_name().namespace() == Some(W);
        if GONE_ANY.contains(&local) || (in_w && GONE_W.contains(&local)) {
            edits.push(Edit { start: n.range().start, end: n.range().end, with: String::new() });
        } else if in_w && local == "fldSimple" {
            if !field_stays(val(n, "instr").unwrap_or("")) {
                edits.extend(unwrap(n));
            }
        } else if in_w && local == "fldChar" {
            match val(n, "fldCharType") {
                Some("begin") => fields.push(Field::default()),
                Some("separate") => {
                    if let Some(f) = fields.last_mut() {
                        f.in_result = true;
                    }
                }
                Some("end") => {
                    if let Some(f) = fields.pop() {
                        f.edits(&mut edits);
                    }
                }
                _ => {}
            }
        } else if in_w && local == "instrText" {
            if let (Some(f), Some(text)) = (fields.last_mut().filter(|f| !f.in_result), n.first_child().filter(|c| c.is_text())) {
                f.instr.push_str(text.text().unwrap_or(""));
                f.places.push(text.range());
            }
        } else if gone.is_some_and(|ids| n.attributes().any(|a| a.namespace() == Some(RELATIONSHIPS) && ids.contains(a.value()))) {
            // a link that went becomes its text; anything else that named a relationship that went goes with its run
            if in_w && local == "hyperlink" {
                edits.extend(unwrap(n));
            } else {
                let run = n.ancestors().find(|a| is_w(*a, "r")).unwrap_or(n);
                edits.push(Edit { start: run.range().start, end: run.range().end, with: String::new() });
            }
        }
    }
    // a field that is not closed is read to its end all the same
    while let Some(f) = fields.pop() {
        f.edits(&mut edits);
    }
    disjoint(edits)
}

/// The edits in order, one that lies inside another left out (an element that goes with the one that holds it).
fn disjoint(mut edits: Vec<Edit>) -> Vec<Edit> {
    edits.sort_by_key(|e| (e.start, std::cmp::Reverse(e.end)));
    let mut end = 0;
    edits.retain(|e| {
        let keep = e.start >= end;
        if keep {
            end = e.end;
        }
        keep
    });
    edits
}

/// The names of the parts that a relationship of the package names (external targets are no part and name nothing).
fn named_targets(file: &Package) -> Result<HashSet<String>, String> {
    let mut named = HashSet::new();
    for rels in file.names().filter(|n| n.ends_with(".rels")) {
        let text = file.text(rels)?;
        let doc = crate::xml_limits::parse(text).map_err(|e| format!("{rels} cannot be read: {e}"))?;
        let internal = doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "Relationship" && n.attribute("TargetMode").is_none_or(|m| !m.eq_ignore_ascii_case("External")));
        named.extend(internal.filter_map(|r| r.attribute("Target")).map(|t| target_name(rels, t)));
    }
    Ok(named)
}

/// Clean every XML part below `word/`.
fn clean_parts(file: &mut Package, removed: &HashMap<String, HashSet<String>>) -> Result<(), String> {
    let all: Vec<String> = file.names().map(String::from).collect();
    for name in all.iter().filter(|n| n.starts_with("word/") && n.ends_with(".xml")) {
        let rels = name.rsplit_once('/').map(|(dir, f)| format!("{dir}/_rels/{f}.rels"));
        let gone = rels.and_then(|r| removed.get(&r));
        let text = file.text(name)?.to_string();
        let doc = crate::xml_limits::parse(&text).map_err(|e| format!("{name} cannot be read: {e}"))?;
        if let Some(text) = apply(&text, part_edits(&doc, gone)) {
            file.set(name, text);
        }
    }
    Ok(())
}

/// Leave out the entries of `[Content_Types].xml` for parts that are gone.
fn tidy_content_types(file: &mut Package) {
    const NAME: &str = "[Content_Types].xml";
    let present: HashSet<String> = file.names().map(String::from).collect();
    let Ok(text) = file.text(NAME).map(str::to_string) else { return };
    let Ok(doc) = crate::xml_limits::parse(&text) else { return };
    let edits: Vec<Edit> = doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "Override" && n.attribute("PartName").is_some_and(|p| !present.contains(p.trim_start_matches('/'))))
        .map(|n| Edit { start: n.range().start, end: n.range().end, with: String::new() })
        .collect();
    if let Some(text) = apply(&text, edits) {
        file.set(NAME, text);
    }
}

/// Take out of `file` what runs or fetches when Word opens it (SEC-094): the relationships to remote templates, objects
/// and files (`links`: hyperlinks to `http(s):` and `mailto:` addresses stay, as in the finished file), the elements and
/// parts of embedded objects, controls, macros and imported chunks, the custom properties, a link or object whose relationship went, and the
/// fields other than page numbers, the table of contents and references. `Err` names the part that cannot be read.
pub(super) fn clean(file: &mut Package, links: bool) -> Result<(), String> {
    let removed = clean_relationships(file, links, !links)?;
    clean_parts(file, &removed.ids)?;
    // a part that only a relationship that went named goes with it
    let named = named_targets(file)?;
    file.retain(|n| !GONE_PARTS.iter().any(|p| n.starts_with(p)) && (!removed.parts.contains(n) || named.contains(n)));
    tidy_content_types(file);
    Ok(())
}

/// Whether a part of the template stays: what pandoc takes its styling from.
fn styling_part(name: &str) -> bool {
    let base = |n: &str| {
        matches!(n, "[Content_Types].xml" | "_rels/.rels" | "word/document.xml" | "word/styles.xml" | "word/numbering.xml" | "word/fontTable.xml" | "word/settings.xml" | "word/_rels/document.xml.rels")
            || n.starts_with("word/theme/")
            || ((n.starts_with("word/header") || n.starts_with("word/footer")) && n.ends_with(".xml"))
    };
    base(name) || name.strip_prefix("word/_rels/").and_then(|r| r.strip_suffix(".rels")).is_some_and(|part| base(&format!("word/{part}")))
}

/// `document.xml` with only its section properties (`w:sectPr`: the page, the margins, the headers and footers): the text of the
/// original is not the template's. A document without a section is an empty one.
fn section_only(text: &str) -> String {
    const EMPTY: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><w:body><w:p/></w:body></w:document>";
    let Ok(doc) = crate::xml_limits::parse(text) else { return EMPTY.to_string() };
    let root = doc.root_element();
    let Some(body) = root.children().find(|n| is_w(*n, "body")) else { return EMPTY.to_string() };
    let Some(sect) = body.children().rfind(|n| is_w(*n, "sectPr")) else { return EMPTY.to_string() };
    let tag = |n: Node| match body.lookup_prefix(W).filter(|p| !p.is_empty()) {
        Some(p) => format!("{p}:{}", n.tag_name().name()),
        None => n.tag_name().name().to_string(),
    };
    // everything up to the body keeps the declarations of the namespaces that the section uses
    format!("{}<{}>{}</{}></{}>", &text[..body.range().start], tag(body), &text[sect.range()], tag(body), tag(root))
}

/// Cut the template (a Word file's parts) down to what pandoc needs for its styling (SEC-094): the styles, numbering, fonts,
/// theme and settings, the section properties of the first document (with its headers and footers), and their own
/// relationships and pictures. No external relationship stays, nor a field, object or macro.
pub(super) fn styling_only(file: &mut Package) -> Result<(), String> {
    if file.names().any(|n| n == "word/document.xml") {
        let text = file.text("word/document.xml").map(str::to_string).unwrap_or_default();
        file.set("word/document.xml", section_only(&text));
    }
    file.retain(|n| styling_part(n) || n.starts_with("word/media/"));
    clean(file, false)?;
    // a picture stays only when a relationship of a part that stayed names it
    let named = named_targets(file)?;
    file.retain(|n| !n.starts_with("word/media/") || named.contains(n));
    Ok(())
}
