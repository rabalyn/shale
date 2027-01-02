//! The text of a page (SITE-007, SITE-017…SITE-020, SITE-027…SITE-036): a note's Markdown turned
//! into the Markdown Hugo builds. Links are resolved by the rules of the editor (`Vault::resolve`),
//! a link to a note that is not published becomes its shown text, pictures are written with their
//! width, the files a page names are collected for copying, and what would trip Hugo up (a lone
//! `$`, a `{{<` that Hugo reads as a shortcode, a page-break div) is made safe. Raw HTML needs two more things (SITE-103, SITE-104):
//! a tag that is never closed is written as text (`html_raw`), and a link or picture in an HTML block, where Goldmark reads no
//! Markdown, is written as HTML by the theme's shortcode (`html_form`).

use super::anchor::{self, Anchor};
use super::drawings;
use super::html_addr;
use super::html_form::{form_at, html_text, img_attrs, Form, Html, Late, Piece};
use super::slug::{encode_url, Layout};
use crate::drawing::ElementLink;
use crate::markdown::export_scope::{FILE_NOT_AVAILABLE, NOT_AVAILABLE};
use crate::markdown::html_raw::{self, Raw};
use crate::markdown::{self, LinkSpan};
use crate::media::outside::{self, Outside};
use crate::media::{media_kind, Kind};
use crate::publish_rules::files::{active_content, file_allowed, privacy_refusal};
use crate::vault::{FileKind, Shown, Vault};
use aws_lc_rs::digest;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// The edits of the links of a body (range and new text) and the ranges that are left as they are.
type LinkEdits = (Vec<(Range<usize>, String)>, Vec<Range<usize>>);

/// What a conversion reads: the vault, where the published notes live, and their page titles.
pub struct Env<'a> {
    pub vault: &'a Vault,
    pub layout: &'a Layout,
    pub titles: &'a HashMap<PathBuf, String>,
    /// the vault's `publish.outside_media` (SITE-096): files from outside the vault are copied to the site only when it is on
    pub outside_media: bool,
    /// the files that a private note links to which is not published (ADDON-036, SITE-056): never copied to the site
    pub private_files: &'a BTreeSet<PathBuf>,
    /// who made the shapes of a drawing that does not say it (SHAPE-113)
    pub makers: &'a crate::shapes::makers::Lookup,
    /// the publish was stopped: what takes long ends
    pub cancel: &'a crate::busy::Cancel,
}

/// What the conversions of all pages collect.
#[derive(Default)]
pub struct State {
    /// the files of the vault that pages embed or link: copied to `static/` (SITE-006)
    pub vault_media: BTreeSet<PathBuf>,
    /// off-vault files that resolve on this device (SITE-036): their path below `static/` and the file
    pub outside_media: BTreeMap<String, PathBuf>,
    /// the drawings that pages embed (SITE-037): the drawing in the vault and its SVG picture
    pub drawings: BTreeMap<PathBuf, (String, (u32, u32))>,
    /// the line of the makers below a drawing that names any, by the address of its picture (SHAPE-113)
    pub credits: BTreeMap<String, Vec<crate::shapes::makers::Piece>>,
    /// the diagrams that pages hold (MERM-014): the name of the SVG file below `media/diagrams/`, its text and its size
    pub diagrams: BTreeMap<String, (String, (u32, u32))>,
    pub warnings: Vec<String>,
    /// links written as links, and links written as plain text
    pub links: usize,
    pub plain: usize,
    /// (page, note it links) between published notes: the backlinks and the graph (SITE-039, SITE-040)
    pub edges: BTreeSet<(PathBuf, PathBuf)>,
    anchors: HashMap<PathBuf, Vec<Anchor>>,
    /// the language of the page converted (the words of a callout without a title, SITE-086)
    pub lang: crate::thesis::Lang,
    /// how many lines of the note as it is stored come before the text that is converted (its front matter), and the note as it is stored, when the
    /// lines of that text may be those of the note (no note was written into it, no line added); `None` when they are not, so no warning names a
    /// line. A line is named only when the stored note has the tag on it (SITE-103).
    pub source: Option<(usize, String)>,
}

/// Where a vault file is copied to, below `static/`, and its URL (SITE-036 says `stable path`).
pub fn vault_media_path(rel: &Path) -> String {
    format!("media/files/{}", crate::vault::rel_to_string(rel))
}

/// Where the picture of a drawing is written, below `static/` (SITE-037): the drawing's name and `.svg`.
pub fn drawing_path(rel: &Path) -> String {
    format!("media/drawings/{}.svg", crate::vault::rel_to_string(rel))
}

/// Where the picture of a diagram is written, below `static/` (MERM-014): a name from a hash of its text, so it is the same in
/// every export.
pub fn diagram_path(name: &str) -> String {
    format!("media/diagrams/{name}")
}

/// Where an off-vault file is copied to: below a folder named by a hash of the link, so the path
/// is the same on every device and never shows where the file is on this one (SITE-036).
fn outside_media_path(target: &str, abs: &Path) -> String {
    let d = digest::digest(&digest::SHA256, target.trim().as_bytes());
    let hash: String = d.as_ref()[..6].iter().map(|b| format!("{b:02x}")).collect();
    format!("media/outside/{hash}/{}", abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

/// The extensions of the files that are copied to the site (SITE-096): pictures, sounds, videos, PDFs and plain
/// documents. Anything else (a script, a web page, an XML or XSL file, a module, an applet) is not: a file of the
/// site's own address can be loaded by the raw HTML of a note.
const DOCUMENT_EXTS: [&str; 17] = ["txt", "md", "markdown", "csv", "tsv", "log", "json", "yaml", "yml", "toml", "rtf", "odt", "ods", "odp", "docx", "xlsx", "pptx"];

/// The picture extensions beyond `media::IMAGE_EXTS` that the site shows; `svg` is copied only after its check.
const SITE_IMAGE_EXTS: [&str; 3] = ["avif", "ico", "svg"];

/// Why a file is not copied to the site, by its extension (SITE-096): `None` when the extension is on the list of
/// pictures, sounds, videos, PDFs and plain documents. A name without an extension is not on it.
fn extension_refusal(path: &Path) -> Option<&'static str> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let known = crate::media::IMAGE_EXTS.contains(&ext.as_str())
        || SITE_IMAGE_EXTS.contains(&ext.as_str())
        || crate::media::AUDIO_EXTS.contains(&ext.as_str())
        || crate::media::VIDEO_EXTS.contains(&ext.as_str())
        || ext == "pdf"
        || DOCUMENT_EXTS.contains(&ext.as_str());
    (!known).then_some("only pictures, sounds, videos, PDFs and plain documents are copied to the site")
}

/// Why a file is not copied to the site (SITE-096): its extension is not on the list of copyable files, it is a web
/// page, or it is an SVG picture that holds script or embedded pages. Used for vault files and for files from
/// outside the vault alike.
pub fn site_refusal(abs: &Path) -> Option<&'static str> {
    extension_refusal(abs).or_else(|| active_content(abs))
}

/// What a link of a note points to on the site.
enum Target {
    /// a published note: its URL
    Page { note: PathBuf, url: String },
    /// a file that is written: its URL, what kind of media it is (none: some other file), its name
    File { url: String, kind: Option<Kind>, name: String },
    /// a drawing that is written as an SVG picture (SITE-037): its URL, its size and its name
    Drawing { url: String, size: (u32, u32) },
    /// an embedded formula SVG (SITE-084), copied as it is: its URL and what it holds
    Formula { url: String, svg: std::sync::Arc<crate::math::svg::FormulaSvg> },
    /// nothing that is written: the link becomes its text
    Plain,
    /// a drawing that the privacy test holds back (SITE-108): the words for a file that is not available, never its name
    Held,
    /// an off-vault file that does not resolve here (SITE-036): the name of the placeholder
    Missing { name: String },
}

fn file_name_of(target: &str) -> String {
    match outside::spot(target) {
        Some(outside::Spot::File(p)) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        Some(outside::Spot::Library { rest, .. }) => rest.rsplit('/').next().unwrap_or("").to_string(),
        None => target.rsplit('/').next().unwrap_or(target).to_string(),
    }
}

fn resolve_target(env: &Env, st: &mut State, from: &Path, l: &LinkSpan) -> Target {
    match env.vault.resolve_media(&l.target, Some(from)) {
        Shown::Vault(rel) => match env.vault.file(&rel).map(|f| f.kind) {
            // a name that two notes share is not a link the site can be sure of (SITE-017)
            Some(FileKind::Note) if env.vault.ambiguity(&l.target, Some(from)).is_some() => Target::Plain,
            Some(FileKind::Note) => env.layout.notes.get(&rel).map_or(Target::Plain, |p| Target::Page { note: rel, url: p.url.clone() }),
            // an embedded diagram of an add-on's format is a picture, written as an SVG below `media/diagrams/` (EXT-393); without the add-on the file is what it always was
            Some(FileKind::Text | FileKind::Other) if l.embed && file_allowed(&rel) && !env.private_files.contains(&rel) && claimed(&rel) => diagram_target(env, st, from, &rel, l),
            Some(FileKind::Text | FileKind::Other) if file_allowed(&rel) => {
                let url = format!("/{}", encode_url(&vault_media_path(&rel)));
                let kind = media_kind(&rel);
                let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                // a formula SVG is copied like any picture; the page sizes it from what it holds (SITE-084)
                let formula = (l.embed && crate::math::svg::is_svg_target(&name)).then(|| crate::math::svg::cached(&env.vault.abs(&rel))).flatten();
                // a file that is no picture, sound, video, PDF or plain document, a page, or a picture with script is not
                // served from the site's address (SITE-096)
                if let Some(why) = site_refusal(&env.vault.abs(&rel)) {
                    st.warnings.push(format!("{}: {} is not published: {why}", crate::vault::rel_to_string(from), l.target));
                    return Target::Plain;
                }
                // a file that a private note links counts as private, also when a published note links it too (ADDON-036)
                if let Some(why) = privacy_refusal(env.private_files, &rel) {
                    st.warnings.push(format!("{}: {} is not published: {why}", crate::vault::rel_to_string(from), l.target));
                    return Target::Plain;
                }
                st.vault_media.insert(rel);
                match formula {
                    Some(svg) => Target::Formula { url, svg },
                    None => Target::File { url, kind, name },
                }
            }
            // an embedded drawing is a picture (SITE-037); a link to one is its text
            Some(FileKind::Drawing) if l.embed => drawing_target(env, st, from, &rel),
            _ => Target::Plain,
        },
        // (a picture that the box "Include images from the web" downloaded into the cache is the setting's own, EDIT-186)
        Shown::Outside(Outside::Found { abs, .. }) if !env.outside_media && !crate::web_images::is_cache_file(&abs) => {
            st.warnings.push(format!("{}: {} is not published: files from outside the vault are only published when Settings → Add-ons → Publishing says so", crate::vault::rel_to_string(from), l.target));
            Target::Missing { name: file_name_of(&l.target) }
        }
        Shown::Outside(Outside::Found { abs, .. }) if site_refusal(&abs).is_some() => {
            st.warnings.push(format!("{}: {} is not published: {}", crate::vault::rel_to_string(from), l.target, site_refusal(&abs).unwrap_or_default()));
            Target::Missing { name: file_name_of(&l.target) }
        }
        Shown::Outside(Outside::Found { abs, kind }) => {
            let path = outside_media_path(&l.target, &abs);
            let name = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let url = format!("/{}", encode_url(&path));
            st.outside_media.insert(path, abs);
            Target::File { url, kind: Some(kind), name }
        }
        Shown::Outside(other) => {
            st.warnings.push(format!("{}: {} is not published: {}", crate::vault::rel_to_string(from), l.target, other.notice().unwrap_or_default()));
            Target::Missing { name: file_name_of(&l.target) }
        }
        _ => Target::Plain,
    }
}

/// The address a link of a drawing gets in its picture (SITE-037, SITE-007): a published note, with
/// its heading when it has one, or a web address; none for a note that is not published, does
/// not exist or is ambiguous, which is then only its text. The address of a note is relative to the
/// picture (`../../public/`), which has no way to know the path the site is served below (SITE-082).
pub(super) fn drawing_href(env: &Env, drawing: &Path, link: &ElementLink) -> Option<String> {
    match link {
        ElementLink::Url(u) => ["http://", "https://", "mailto:"].iter().any(|p| u.to_ascii_lowercase().starts_with(p)).then(|| u.clone()),
        ElementLink::Note { target, heading } => {
            let note = env.vault.resolve(target, Some(drawing)).filter(|_| !target.is_empty() && env.vault.ambiguity(target, Some(drawing)).is_none())?;
            let url = env.layout.notes.get(&note)?.url.clone();
            let id = heading.as_deref().and_then(|h| anchor::id_in(&anchor::anchors(&crate::markdown::export_prep::note_text_quiet(env.vault, &note)), h));
            let up = "../".repeat(drawing_path(drawing).matches('/').count());
            let url = url.trim_start_matches('/');
            Some(id.map_or(format!("{up}{url}"), |id| format!("{up}{url}#{}", encode_url(&id))))
        }
    }
}

/// The picture of the drawing `rel`, embedded by the note `from` (SITE-037): drawn once, written
/// below `static/media/drawings/`. A drawing that cannot be read or is empty is a placeholder and a warning. A drawing that does not pass the privacy
/// test every file passes (`privacy_refusal`, SITE-108) is not read: the words for a file that is not available, and a warning.
fn drawing_target(env: &Env, st: &mut State, from: &Path, rel: &Path) -> Target {
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(why) = privacy_refusal(env.private_files, rel) {
        let w = format!("{}: the drawing {} is not published: {why}", crate::vault::rel_to_string(from), crate::vault::rel_to_string(rel));
        if !st.warnings.contains(&w) {
            st.warnings.push(w);
        }
        return Target::Held;
    }
    if !st.drawings.contains_key(rel) {
        match drawings::draw(env, rel, &mut st.warnings) {
            Ok((svg, size, drawn)) => {
                let line = drawn.line(env.makers);
                if !line.is_empty() {
                    st.credits.insert(format!("/{}", encode_url(&drawing_path(rel))), line);
                }
                st.drawings.insert(rel.to_path_buf(), (svg, size));
            }
            Err(why) => {
                let w = format!("{}: the drawing {} is not published: {why}", crate::vault::rel_to_string(from), name);
                if !st.warnings.contains(&w) {
                    st.warnings.push(w);
                }
                return Target::Missing { name };
            }
        }
    }
    Target::Drawing { url: format!("/{}", encode_url(&drawing_path(rel))), size: st.drawings[rel].1 }
}

/// Whether a usable format of an add-on claims the file (the longest suffix decides, so `a.x.svg` is a diagram while the add-on is there).
fn claimed(rel: &Path) -> bool {
    matches!(crate::diagram_embed::service().claim(rel), crate::diagram_embed::Claim::Usable(_))
}

/// The picture of the diagram `rel`, embedded by the note `from` (EXT-393): the page the link names as an SVG below `static/media/diagrams/`, once for each page, with the plain web links of its
/// items. A diagram that cannot be had is a placeholder and a warning, never a failed export.
fn diagram_target(env: &Env, st: &mut State, from: &Path, rel: &Path, l: &LinkSpan) -> Target {
    use crate::diagram_embed::{for_export, Exported};
    let name = rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match for_export(rel, &env.vault.abs(rel), l.heading.as_deref(), crate::diagram_embed::Form::Site, &|| env.cancel.is_cancelled()) {
        Exported::Unclaimed => Target::Plain,
        Exported::Failed(why) => {
            let w = format!("{}: {why}", crate::vault::rel_to_string(from));
            if !st.warnings.contains(&w) {
                st.warnings.push(w);
            }
            Target::Missing { name }
        }
        Exported::Picture(p) => {
            let file = format!("{}.svg", p.name);
            let size = (p.width.ceil() as u32, p.height.ceil() as u32);
            let url = format!("/{}", encode_url(&diagram_path(&file)));
            st.diagrams.entry(file).or_insert((p.svg, size));
            Target::Drawing { url, size }
        }
    }
}

/// `s` as literal text in Markdown (and nothing Hugo would take for math or a shortcode).
pub fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "\\`*_[]<$~|".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The alt text and the width of an embed (SITE-034): `![[x.png|Sea|300]]` is "Sea" and 300, `![[x.png|300]]`
/// has no alt text, `![alt](x.png)` has none, `![alt|300](x.png)` (Obsidian's form) 300.
fn embed_parts(l: &LinkSpan) -> (String, Option<u32>) {
    let alias = l.alias.clone().unwrap_or_default();
    match l.embed_width() {
        Some(w) => (alias.rsplit_once('|').map(|(a, _)| a.trim().to_string()).unwrap_or_default(), Some(w as u32)),
        None => (alias, None),
    }
}

/// The text of a link to a note that is written (SITE-019): its alias, else the title of the note
/// (with the heading it points to). A link written with an alias of the note (`by_alias`, LINK-024)
/// shows the name as it was written, not the note's title.
fn page_text(l: &LinkSpan, title: &str, by_alias: bool) -> String {
    if by_alias && l.alias.is_none() {
        return l.display();
    }
    match (&l.alias, &l.heading) {
        (Some(a), _) => a.clone(),
        (None, Some(h)) if l.target.is_empty() => h.clone(),
        (None, Some(h)) => format!("{title} > {h}"),
        (None, None) => title.to_string(),
    }
}

/// An embed for the theme's render hook (SITE-034, SITE-035, SITE-037): the title tells it how the
/// file is shown (`player=audio|video|pdf`, `drawing=WxH`) and how wide (`width=N`), separated by `;`.
pub(super) fn embed(alt: &str, url: &str, parts: &[String]) -> String {
    // (a line break in the alt text of a diagram is a character reference, so no line of it can start a block)
    let alt = alt.replace('\n', "&#10;");
    if parts.is_empty() {
        format!("![{}]({url})", escape(&alt))
    } else {
        format!("![{}]({url} \"shale:{}\")", escape(&alt), parts.join(";"))
    }
}

/// The title of a link to a published person note (PPL-019, PPL-020): `shale:person=<light>,<dark>`, and `;group=<light>,<dark>`
/// for a person with a group colour too, for the theme's partial `shale-link.html`, which turns it into the class `shale-person` and its custom
/// properties. Only the hex forms Shale computes (`people::colour`) are written, never a word of the note; empty for a note with
/// no colour. A link the export writes as plain text never gets here.
fn person_title(note: &Path) -> String {
    use crate::people::colour::{self, Shape};
    let c = colour::of_path(note);
    let (Some(light), Some(dark)) = (c.site_light_hex(), c.site_dark_hex()) else { return String::new() };
    let group = match c.shape() {
        Shape::Split { group, .. } => format!(";group={},{}", group.paper_hex(), group.site_dark_hex()),
        _ => String::new(),
    };
    format!("shale:person={light},{dark}{group}")
}

/// What stands for one link: the piece is written as Markdown in a paragraph and as HTML in an HTML block (SITE-104).
fn render_link(env: &Env, st: &mut State, from: &Path, l: &LinkSpan, in_line: bool) -> Piece {
    let (alt, width) = if l.embed { embed_parts(l) } else { (String::new(), None) };
    // (an alt text that is only the path of a note or file that is not published goes, SITE-107)
    let alt = if html_addr::unpublished_path(env, from, &alt) { String::new() } else { alt };
    // the label of a `[text](…)` link is Markdown already; an alias of a wiki link is text
    let markdown = l.markdown_style;
    match resolve_target(env, st, from, l) {
        Target::Page { note, url } => {
            let anchors = st.anchors.entry(note.clone()).or_insert_with(|| anchor::anchors(&crate::markdown::export_prep::note_text_quiet(env.vault, &note)));
            let id = l.heading.as_deref().and_then(|h| anchor::id_in(anchors, h));
            let dest = id.map_or(url.clone(), |id| format!("{url}#{}", encode_url(&id)));
            let title = env.titles.get(&note).cloned().unwrap_or_default();
            if note != from {
                st.edges.insert((from.to_path_buf(), note.clone()));
            }
            st.links += 1;
            let text = if l.embed && !alt.is_empty() { alt } else { page_text(l, &title, env.vault.is_alias_link(&l.target)) };
            Piece::Link { dest, text, markdown, mark: person_title(&note) }
        }
        Target::File { url, kind: Some(kind), .. } if l.embed => {
            let player = match kind {
                Kind::Image => None,
                Kind::Audio => Some("audio"),
                Kind::Video => Some("video"),
                Kind::Pdf => Some("pdf"),
            };
            // a height and, for a PDF, a page (SITE-087); a sound has no height
            let ask = l.embed_ask();
            // (a picture or a video has one only with a width, `|300x200`; a PDF also by `#height=400`)
            let height = ask.height.filter(|_| kind == Kind::Pdf || (kind != Kind::Audio && width.is_some())).map(|h| h as u32);
            let page = ask.page.filter(|_| kind == Kind::Pdf);
            let parts: Vec<String> = player.map(|p| format!("player={p}")).into_iter().chain(width.map(|w| format!("width={w}"))).chain(height.map(|h| format!("height={h}"))).chain(page.map(|p| format!("page={p}"))).collect();
            Piece::Embed { alt, url, parts }
        }
        Target::Formula { url, svg } => {
            // the picture of the formula, its alt text the TeX; in a line it sits on the baseline (the descent), alone it is a block (SITE-084)
            let em = |v: f32| format!("{v:.4}").trim_end_matches('0').trim_end_matches('.').to_string();
            let parts = vec![format!("formula={}x{}", em(svg.descent), em(svg.height.max(svg.descent))), format!("place={}", if in_line { "inline" } else { "block" })];
            Piece::Embed { alt: if alt.is_empty() { svg.tex.clone() } else { alt }, url, parts }
        }
        Target::Drawing { url, size: (w, h) } => {
            let parts: Vec<String> = [format!("drawing={w}x{h}")].into_iter().chain(width.map(|w| format!("width={w}"))).collect();
            Piece::Embed { alt, url, parts }
        }
        Target::File { url, name, .. } => {
            st.links += 1;
            let text = if l.embed {
                if alt.is_empty() {
                    name
                } else {
                    alt
                }
            } else {
                l.alias.clone().unwrap_or(name)
            };
            Piece::Link { dest: url, text, markdown, mark: String::new() }
        }
        Target::Missing { name } => {
            st.plain += 1;
            Piece::Missing { name }
        }
        Target::Held => {
            st.plain += 1;
            Piece::Text { text: if alt.is_empty() { FILE_NOT_AVAILABLE.to_string() } else { alt }, markdown }
        }
        Target::Plain => {
            st.plain += 1;
            // an embed that is not written, with no words of the author's own, never shows its target: it could be the name and folder of a note that is not published (SITE-106)
            let text = if l.embed {
                if alt.is_empty() {
                    (if markdown::transclusion::names_a_note(&l.target) { NOT_AVAILABLE } else { FILE_NOT_AVAILABLE }).to_string()
                } else {
                    alt
                }
            } else {
                l.display()
            };
            Piece::Text { text, markdown }
        }
    }
}

/// The address on the site of the note or file that an address of a raw HTML tag names (SITE-107): the one a Markdown link to it gets, a path from the root of the
/// site (`/media/files/a.png`, `/other/#head`). `None` for what is not published, is missing or is ambiguous. What the check says on the way is dropped, as it names
/// the address.
pub(super) fn site_address(env: &Env, st: &mut State, from: &Path, target: &str, heading: Option<&str>) -> Option<String> {
    let link = LinkSpan { range: 0..0, target_range: 0..0, target: target.to_string(), heading: heading.filter(|h| !h.is_empty()).map(str::to_string), alias: None, embed: false, markdown_style: false, title: None };
    let before = st.warnings.len();
    let piece = render_link(env, st, from, &link, false);
    st.warnings.truncate(before);
    match piece {
        Piece::Link { dest, .. } => Some(dest),
        _ => None,
    }
}

/// `value` of a property with its links taken out (SITE-010): a link to a published note is its
/// shown text, any other link its alias, or nothing when it has none.
pub fn flatten_links(env: &Env, from: &Path, value: &str) -> String {
    let mut out = value.to_string();
    for l in markdown::find_links(value).into_iter().rev() {
        let published = env.vault.resolve(&l.target, Some(from)).filter(|r| env.layout.notes.contains_key(r));
        let text = match (&published, &l.alias) {
            (_, Some(a)) => a.clone(),
            (Some(r), None) => page_text(&l, env.titles.get(r).map_or("", String::as_str), env.vault.is_alias_link(&l.target)),
            (None, None) => String::new(),
        };
        out.replace_range(l.range.clone(), &text);
    }
    // (a tag with an address that is not a web address would be shown as characters, with the address in it: SITE-107)
    html_addr::without_address_tags(&out)
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

/// `$` outside code, math and links that Hugo would take for the start of math (SITE-028): only
/// what Shale reads as math (EDIT-046) is math, so `costs $5 and $10` gets `\$`. Not in raw HTML (an HTML block, a tag, the text
/// of a `<script>`): Goldmark reads no math there, so a backslash would show (SITE-104).
fn dollar_edits(body: &str, keep: &[Range<usize>], raw: &Raw, edits: &mut Vec<(Range<usize>, String)>) {
    let fenced = markdown::fenced_code_lines(body);
    for (li, (off, line)) in markdown::lines_with_offsets(body).into_iter().enumerate() {
        if fenced.get(li).copied().unwrap_or(false) || !line.contains('$') {
            continue;
        }
        let code: Vec<Range<usize>> = markdown::inline_code_ranges(line).into_iter().map(|r| off + r.start..off + r.end).collect();
        for (i, _) in line.match_indices('$') {
            let at = off + i;
            let escaped = i > 0 && line.as_bytes()[i - 1] == b'\\';
            if !escaped && !code.iter().chain(keep).any(|r| r.contains(&at)) && !raw.is_raw(at) {
                edits.push((at..at + 1, "\\$".into()));
            }
        }
    }
}

/// Hugo reads `{{< … >}}` and `{{% … %}}` in a page as a shortcode, and fails the build on one it does
/// not know: written as Hugo's own escape, `{{</* … */>}}`, a note shows the text as it wrote it.
pub(super) fn neutralize_shortcodes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = ["{{<", "{{%"].iter().filter_map(|o| rest.find(o)).min() {
        let open = rest.as_bytes()[at + 2] as char;
        let close = if open == '<' { ">}}" } else { "%}}" };
        out.push_str(&rest[..at]);
        let after = &rest[at + 3..];
        match after.find(close) {
            Some(end) => {
                out.push_str(&format!("{{{{{open}/*{}*/{close}", &after[..end]));
                rest = &after[end + 3..];
            }
            None => {
                // no end: Hugo would fail on it, so it is written as characters
                out.push_str("&#123;&#123;");
                out.push(open);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The `mermaid` blocks of `body` that Shale can draw, as edits (MERM-014): the block becomes an image of its SVG file
/// (written below `media/diagrams/`) with the code as its alt text, so the page needs no script. A block that cannot be
/// drawn stays the code block and the summary says why. What stands in its place is a marker of `late`: the picture is written
/// when it is known whether the place is an HTML block (SITE-104), and no other edit touches it.
fn diagram_edits(st: &mut State, from: &Path, lines: &[(usize, &str)], edits: &mut Vec<(Range<usize>, String)>, late: &mut Late) {
    let texts: Vec<&str> = lines.iter().map(|l| l.1).collect();
    for fence in crate::syntax::fences(&texts).into_iter().filter(|f| f.lang == "mermaid" && f.closed) {
        let code: Vec<&str> = texts[fence.open + 1..fence.end - 1].to_vec();
        let text = code.join("\n");
        let list = match crate::mermaid::export::draw(&text) {
            Ok(list) => list,
            Err(why) => {
                st.warnings.push(format!("{}: a diagram is published as its code: {why}", crate::vault::rel_to_string(from)));
                continue;
            }
        };
        let name = crate::mermaid::export::file_name(&text);
        let size = (list.width.ceil().max(1.0) as u32, list.height.ceil().max(1.0) as u32);
        st.diagrams.entry(name.clone()).or_insert_with(|| (crate::mermaid::svg::write(&list), size));
        // the alt text is the code (a line break is a character reference in Markdown, so no line of it can start a block)
        let alt = code.iter().filter(|l| !l.trim().is_empty()).map(|l| l.trim_end()).collect::<Vec<_>>().join("\n");
        let range = lines[fence.open].0..lines[fence.end - 1].0 + lines[fence.end - 1].1.len();
        let url = format!("/{}", encode_url(&diagram_path(&name)));
        edits.push((range, late.embed(Piece::Embed { alt, url, parts: vec![format!("diagram={}x{}", size.0, size.1)] })));
    }
}

/// Apply `edits` to `text`: they do not overlap; two that start at the same place are applied so that the one with the longer range comes second.
fn apply(text: &str, edits: &mut [(Range<usize>, String)]) -> String {
    edits.sort_by_key(|e| (e.0.start, e.0.end));
    let mut out = text.to_string();
    for (range, with) in edits.iter().rev() {
        out.replace_range(range.clone(), with);
    }
    out
}

/// Where a place of the text after `edits` (sorted, as [`apply`] leaves them) was in the text before: `None` inside what an edit wrote.
fn before_edits(edits: &[(Range<usize>, String)], now: usize) -> Option<usize> {
    let mut delta: isize = 0;
    for (range, with) in edits {
        let start = (range.start as isize + delta) as usize;
        if now < start {
            break;
        }
        if now < start + with.len() {
            return None;
        }
        delta += with.len() as isize - range.len() as isize;
    }
    Some((now as isize - delta) as usize)
}

/// The first edits of a text, the ones that change its lines (a page break, the blank lines around an aligned block, a diagram): the
/// text they make, which is what Goldmark reads, up to the links.
fn structure(st: &mut State, from: &Path, body: &str, late: &mut Late) -> (String, Vec<(Range<usize>, String)>) {
    let lines = markdown::lines_with_offsets(body);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    diagram_edits(st, from, &lines, &mut edits, late);
    // a page break leaves no trace (SITE-031)
    for i in markdown::page_break_lines(body) {
        edits.push((lines[i].0..lines[i].0 + lines[i].1.len(), String::new()));
    }
    // markdown inside an aligned block needs blank lines around its two edges (SITE-032)
    for b in markdown::align_blocks(body) {
        edits.push((lines[b.open].0 + lines[b.open].1.len()..lines[b.open].0 + lines[b.open].1.len(), "\n".into()));
        edits.push((lines[b.close].0..lines[b.close].0, "\n".into()));
    }
    let text = apply(body, &mut edits);
    (text, edits)
}

/// The openers that were written as text (SITE-103), said in `st.warnings`: the note, the tag by its name and, when the line is known, its line. Never
/// a word of the note. At most five are named; the rest are counted.
fn warn_unclosed(st: &mut State, from: &Path, found: &html_raw::Fixed, line_of: &dyn Fn(&html_raw::Problem) -> Option<usize>) {
    let (comments, others): (Vec<&html_raw::Problem>, Vec<&html_raw::Problem>) = found.problems.iter().partition(|p| p.tag == "<!--");
    say_openers(st, from, &others, line_of);
    // (an opener `<!--` that is never closed was said already, when the comments of the note were read (EDIT-317): once is enough; one that only Goldmark takes for one is said here)
    let who = format!("“{}”, line ", crate::vault::rel_to_string(from));
    if !st.warnings.iter().any(|w| w.starts_with(&who) && w.contains("“<!--” is never closed")) {
        say_openers(st, from, &comments, line_of);
    }
}

fn say_openers(st: &mut State, from: &Path, found: &[&html_raw::Problem], line_of: &dyn Fn(&html_raw::Problem) -> Option<usize>) {
    let note = crate::vault::rel_to_string(from);
    for p in found.iter().take(5) {
        let at = line_of(p).map_or(String::new(), |n| format!(" in line {n}"));
        st.warnings.push(format!("{note}: {}{at} is never closed and would hide the text below it; it is published as text, not as a tag", p.tag));
    }
    if found.len() > 5 {
        st.warnings.push(format!("{note}: {} more tags that are never closed are published as text", found.len() - 5));
    }
}

/// The links of `body` as edits: a link in a paragraph is Markdown, one in an HTML block is HTML, of one in a tag or in the text of a
/// `<script>` only the words stay (SITE-104). The ranges of the links are given back, so no `$` of them is changed.
fn link_edits(env: &Env, st: &mut State, from: &Path, body: &str, raw: &Raw, math: &[Range<usize>], late: &mut Late) -> LinkEdits {
    let (mut edits, mut kept) = (Vec::new(), Vec::new());
    for l in markdown::find_links(body) {
        if math.iter().any(|m| overlaps(m, &l.range)) {
            continue;
        }
        // a picture tag whose address `html_addr` wrote already (`<img src=pic.png>`, which is no link until its address is in quotes): it is done
        if late.marks(&body[l.range.clone()]) {
            kept.push(l.range);
            continue;
        }
        let tag = body[l.range.clone()].starts_with('<').then(|| &body[l.range.clone()]);
        let form = form_at(raw, l.range.start, tag.is_some());
        if form == Form::Words {
            edits.push((l.range.clone(), late.clean(html_text(&words_of(env, from, &l)))));
        } else if form != Form::Leave {
            let in_line = crate::reader::embed_is_in_a_line(body, &l.range);
            let piece = render_link(env, st, from, &l, in_line);
            let written = if form == Form::Html {
                match piece.html(tag.map(|t| own_attrs(env, from, t)).as_ref()) {
                    Html::Text(text) => late.clean(text),
                    Html::Short(code) => late.done(code),
                }
            } else {
                late.clean(piece.markdown())
            };
            edits.push((l.range.clone(), written));
        }
        kept.push(l.range);
    }
    (edits, kept)
}

/// The Markdown Hugo builds for the text `body` of the note `from` (without its front matter). Goldmark reads no Markdown in an HTML
/// block and a browser reads the rest of a page as the content of a tag it never sees closed (SITE-103, SITE-104), so: the lines
/// are settled first (callouts, page breaks, aligned blocks, diagrams); then every opener that is never closed is written as text; then
/// the HTML blocks of that text are found, and a link or picture in one is written as HTML (the shortcode `shale-html` of the theme),
/// elsewhere as Markdown.
pub fn convert(env: &Env, st: &mut State, from: &Path, body: &str) -> String {
    let expanded = super::callout::expand(body, st.lang);
    let mut late = Late::new(&expanded);
    let (laid, settled) = structure(st, from, &expanded, &mut late);
    let spans = |t: &str| -> Vec<Range<usize>> { markdown::find_math(t).iter().map(|m| m.range.clone()).collect() };
    let fixed = html_raw::fix_unclosed(&laid, &spans(&laid));
    // (the lines of the note are known when no callout and no note was written into the text, not inside a text that an edit wrote, and when
    // the stored note has the tag on that line)
    let known = (expanded == body).then(|| st.source.clone()).flatten();
    // the line of the note of a place in the text that the edits made, when the stored note has `needle` on it
    let note_line = |at: usize, needle: &str| {
        let (base, stored) = known.as_ref()?;
        let old = before_edits(&settled, at)?.min(body.len());
        let n = base + body[..old].matches('\n').count() + 1;
        stored.lines().nth(n - 1).filter(|line| line.to_ascii_lowercase().contains(needle)).map(|_| n)
    };
    let line_of = |p: &html_raw::Problem| note_line(p.at, &p.tag.trim_end_matches('>').to_ascii_lowercase());
    warn_unclosed(st, from, &fixed, &line_of);
    let clean = fixed.text;
    // (every line of `clean` is a line of `laid`, so a place of the one is a place of the other by its line)
    let held_line = |at: usize, needle: &str| note_line(line_start(&laid, clean[..at].matches('\n').count()), needle);
    let math = spans(&clean);
    let raw = html_raw::analyse(&clean, &math);
    let mut addresses = html_addr::clean(env, st, from, &clean, &raw, &mut late, &held_line);
    // an address that was rewritten or taken out is read again: the places have moved
    let (text, math, raw) = if addresses.is_empty() {
        (clean, math, raw)
    } else {
        let text = apply(&clean, &mut addresses);
        let math = spans(&text);
        let raw = html_raw::analyse(&text, &math);
        (text, math, raw)
    };
    late.resolve(&text, &|at| raw.block_at(at).is_some());
    let (mut edits, mut keep) = link_edits(env, st, from, &text, &raw, &math, &mut late);
    keep.extend(math);
    dollar_edits(&text, &keep, &raw, &mut edits);
    crate::colour_tags::readable_marks(&late.assemble(&apply(&text, &mut edits)))
}

/// The attributes of a picture tag of the note that the page keeps; a text that is only the path of a note or file that is not published goes (SITE-107).
fn own_attrs(env: &Env, from: &Path, tag: &str) -> super::html_form::ImgAttrs {
    let mut a = img_attrs(tag);
    for text in [&mut a.alt, &mut a.title] {
        *text = text.take().filter(|t| !html_addr::unpublished_path(env, from, t));
    }
    a
}

/// The words of a link where nothing can be a link (in a tag, a script): its text as typed, and for an embed with no words of its own of a note or file that the site
/// does not publish the neutral ones, as in a paragraph (SITE-106).
fn words_of(env: &Env, from: &Path, l: &LinkSpan) -> String {
    let shown = |rel: &PathBuf| env.layout.notes.contains_key(rel) || (!env.vault.notes.contains_key(rel) && privacy_refusal(env.private_files, rel).is_none());
    if !l.embed || l.alias.is_some() || env.vault.resolve(&l.target, Some(from)).as_ref().is_some_and(shown) {
        return l.display();
    }
    let neutral = if markdown::transclusion::names_a_note(&l.target) { NOT_AVAILABLE } else { FILE_NOT_AVAILABLE };
    neutral.to_string()
}

/// Where line `k` (counted from 0) of `text` starts.
fn line_start(text: &str, k: usize) -> usize {
    if k == 0 {
        0
    } else {
        text.match_indices('\n').nth(k - 1).map_or(text.len(), |(i, _)| i + 1)
    }
}
