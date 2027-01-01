//! Everything an export writes (SITE-001, SITE-002, SITE-009): worked out in memory from the vault,
//! so a dry run lists it and a real run writes it without having to decide anything more.

use super::anchor;
use super::boards;
use super::body::{self, Env, State};
use super::front::{self, Page};
use super::slug::Layout;
use super::theme;
use crate::busy::Cancel;
use crate::markdown;
use crate::publish_rules::choice::{board_tags, choice_by, vault_name, Choice};
use crate::publish_rules::rules;
use crate::shapes::makers::Lookup;
use crate::shapes::makers::Piece;
use crate::vault::{rel_to_string, Vault};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// What a file of the site is made of.
pub enum Content {
    Text(String),
    /// a file of this computer, copied
    Copy(PathBuf),
}

/// A file of the site tree, by its path below the output folder (`/` separated).
pub struct OutFile {
    pub path: String,
    pub content: Content,
}

/// The site an export writes.
pub struct Export {
    pub files: Vec<OutFile>,
    /// the notes that are published: (path in the vault, the file below `content/`), in path order
    pub notes: Vec<(String, String)>,
    /// the media files that are written (their paths in the tree)
    pub media: Vec<String>,
    /// the text files of the vault whose text is written into pages as code blocks (PDF-046, SITE-106): the personal-data check reads them too
    pub text_files: Vec<PathBuf>,
    /// links written as links, and links written as plain text (SITE-015)
    pub links: usize,
    pub plain: usize,
    pub warnings: Vec<String>,
    /// why the site has no note, when it has none (SITE-001, SITE-051)
    pub empty_because: Option<String>,
}

fn secs(t: Option<std::time::SystemTime>) -> Option<i64> {
    t.and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64)
}

/// The text of a note below its front matter.
fn body_of(text: &str) -> &str {
    let n = markdown::front_matter_lines(text);
    let at: usize = text.split_inclusive('\n').take(n).map(str::len).sum();
    &text[at..]
}

fn flagged(text: &str) -> bool {
    markdown::front_matter_values(text).iter().any(|(k, v)| k == "folder-note" && v.first().is_some_and(|v| v.trim().eq_ignore_ascii_case("true")))
}

/// The text of the hello-world page of a site without a note (SITE-001): fixed, nothing of the
/// vault, its notes or this computer is in it (SITE-010).
const HELLO_TITLE: &str = "Hello from Shale";

/// The user guide note about publishing, on the project's web page (the program has no other base
/// address of the guide); a test checks that the file exists.
pub const HELLO_GUIDE: &str = "https://github.com/rabalyn/shale/blob/main/docs/userguide/Publishing%20a%20vault.md";

fn hello_page(exported: i64) -> String {
    let (days, sod) = (exported.div_euclid(86_400), exported.rem_euclid(86_400));
    let (y, m, d) = crate::time::civil_from_days(days);
    let page = Page { title: HELLO_TITLE, tags: &[], lastmod: None };
    format!(
        "{}This page was published with Shale. It shows that publishing and the build of the site work.\n\nNo notes are chosen for publishing yet.\n\nTo publish notes, open Settings → Add-ons → Publishing in Shale for your vault, turn publishing on, choose notes (all notes, folders or tags, or `publish: true` in a note) and publish again. [How publishing works]({HELLO_GUIDE})\n\nExported at {y:04}-{m:02}-{d:02} {} UTC.\n",
        front::front_matter(&page, "", &|v| v.to_string()),
        crate::time::hhmm(sod)
    )
}

/// The site without a note: the config, the theme, empty data files and the hello-world page. The
/// site is called after Shale, not after the vault, so that nothing of the vault is in it.
fn empty_site(why: String, address: Option<&str>, warnings: Vec<String>) -> Export {
    let mut files = theme::files("Shale site", address).into_iter().map(|(path, text)| OutFile { path, content: Content::Text(text) }).collect::<Vec<_>>();
    for name in ["backlinks", "graph"] {
        let text = if name == "graph" { "{\"nodes\": [], \"links\": []}\n" } else { "{}\n" };
        files.push(OutFile { path: format!("data/{name}.json"), content: Content::Text(text.into()) });
    }
    files.push(OutFile { path: "content/_index.md".into(), content: Content::Text(hello_page(crate::time::now())) });
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Export { files, notes: vec![], media: vec![], text_files: vec![], links: 0, plain: 0, warnings, empty_because: Some(why) }
}

/// The notes of `vault` the publishing rules choose and those they hold back (SITE-002, SITE-056).
pub fn choice(vault: &Vault, settings: &crate::vault_state::VaultSettings) -> Choice {
    choice_by(vault, settings, &settings.publish, "publish")
}

/// Work out the site of `vault`, whose libraries (MEDIA-014) are set. Reads the vault, never writes it.
#[cfg(test)]
pub fn build(vault: &Vault) -> Result<Export, String> {
    build_with(vault, false, &Lookup::new(vault.root.clone(), Vec::new()), &Cancel::default())
}

/// The title of every published page: a folder note is its folder's page, unless it has a title of its own; a title with a link in it could name a note that is not
/// published, so the title line is the title then. The notes are read without their versions of the person's (OWN-020).
fn page_titles(vault: &Vault, published: &[PathBuf], layout: &Layout, folder_title: &dyn Fn(&Path) -> String) -> HashMap<PathBuf, String> {
    let section_of: HashMap<&PathBuf, &PathBuf> = layout.folder_notes.iter().map(|(dir, note)| (note, dir)).collect();
    let text_of = |rel: &Path| markdown::export_prep::note_text_quiet(vault, rel);
    published
        .iter()
        .map(|rel| {
            let own = markdown::front_matter_values(&text_of(rel)).iter().any(|(k, v)| k == "title" && v.iter().any(|t| !t.trim().is_empty()));
            let title = match section_of.get(rel) {
                Some(dir) if !own => folder_title(dir),
                _ => front::page_title(rel, &text_of(rel)),
            };
            // a title with a link in it could name a note that is not published: the title line is the title then
            let title = if title.contains("[[") || title.contains("](") { crate::vault::title_of(&rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).to_string() } else { title };
            // (and a title is text: a tag in it that holds an address is not shown with it, SITE-107)
            (rel.clone(), super::html_addr::without_address_tags(&title))
        })
        .collect()
}

/// An error when the export was stopped.
pub(super) fn refuse_stopped(cancel: &Cancel) -> Result<(), String> {
    if cancel.is_cancelled() {
        return Err("The export was stopped; nothing was written.".into());
    }
    Ok(())
}

/// [`build`], with where the makers of shapes are asked (SHAPE-113) and the images from the web included also when the vault's `publish.web_images` is off (`web_images`: the command line's `--web-images`, EDIT-186).
pub fn build_with(vault: &Vault, web_images: bool, makers: &Lookup, cancel: &Cancel) -> Result<Export, String> {
    markdown::export_prep::begin();
    // SYNC-264: the notes and files of a drive that is away would be missing in the site that takes the place of the whole one
    crate::git::drives::check(&vault.root)?;
    // DATA-063: so would those of a folder that cannot be read
    let unread_folders = crate::vault::unread_folders::refuse(&vault.root)?;
    let settings = rules::read_settings(&vault.root)?;
    let address = super::address::check(&settings.publish.site_address).map_err(|e| format!("{e} (publish.site_address in .shale/settings.json)"))?;
    if !settings.publish.enabled {
        return Ok(empty_site("Publishing is off for this vault (publish.enabled in .shale/settings.json), so the site has no note".into(), address.as_deref(), vec![]));
    }
    // a note with a marker of the person's version that has no partner is left out of the site, and the result says so (OWN-020)
    let chosen = choice(vault, &settings);
    let (published, refused): (Vec<PathBuf>, Vec<PathBuf>) = chosen.chosen.iter().cloned().partition(|rel| markdown::export_prep::refusal(vault, rel).is_none());
    let mut refused: Vec<String> = refused.iter().filter_map(|rel| markdown::export_prep::refusal(vault, rel)).collect();
    // a note that cannot be read is not published, and the result says so (#1488)
    refused.extend(chosen.unreadable_words(vault));
    refused.extend(unread_folders);
    if published.is_empty() {
        return Ok(empty_site("No note is chosen for publishing by the rules of this vault, so the site has no note".into(), address.as_deref(), refused));
    }
    // what is read of a note for its title, its flags and its place is read without its versions of the person's (OWN-020); the page itself is made by `expand`, which strips first
    let text_of = |rel: &Path| markdown::export_prep::note_text_quiet(vault, rel);
    let raw_of = |rel: &Path| vault.notes.get(rel).map_or("", |n| n.text.as_str());
    let name = vault_name(vault);
    let layout = Layout::build(&published, &name, &|n| flagged(&text_of(n)));
    let folder_title = |dir: &Path| if dir.as_os_str().is_empty() { name.clone() } else { dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() };
    // the title of a page: a folder note is its folder's page
    let titles = page_titles(vault, &published, &layout, &folder_title);
    let chosen: std::collections::HashSet<&Path> = published.iter().map(PathBuf::as_path).collect();
    let private_files = rules::private_linked_files(vault, &settings, &chosen)?;
    let env = Env { vault, layout: &layout, titles: &titles, outside_media: settings.publish.outside_media, private_files: &private_files, makers, cancel };
    // the notes the expansion may write into a page: the published ones, and no other (SITE-106)
    let judge = super::scope::Site(&env);
    let shown = markdown::export_scope::Published::new(&judge);
    let mut st = State::default();
    st.warnings.extend(refused);
    let mut files: Vec<OutFile> = Vec::new();
    let mut notes = Vec::new();
    let mut board_data: BTreeMap<String, Value> = BTreeMap::new();
    let mut bibliographies = crate::thesis::export::Bibliographies::for_site(vault, &private_files);
    for rel in &published {
        // a stopped export makes no site: an incomplete one would take the place of an earlier, whole one
        refuse_stopped(cancel)?;
        // the comments are gone, a carousel of images shows every image, with its caption (SITE-085, SITE-083)
        // (a block that has an ID gets an anchor where the marker was, LINK-009)
        // the embedded notes are written out first (LINK-019, #766)
        let embedded = markdown::export_embeds::expand(vault, rel, raw_of(rel), markdown::export_scope::Scope::Only(&shown));
        st.warnings.extend(shown.take_warnings());
        // the images from the web are fetched into the cache and published with the site, or stay links (EDIT-186, #793)
        let web = crate::web_images::for_export(&embedded, web_images || settings.publish.web_images, None);
        // (the lines of the note are those of its text when no note was written into it and none was taken out, so a warning can name a line, SITE-103)
        let own_lines = web.text.matches('\n').count() == raw_of(rel).matches('\n').count();
        st.warnings.extend(web.warnings.into_iter().map(|w| format!("{}: {w}", rel_to_string(rel))));
        let embedded = web.text;
        let prepared = markdown::export_prep::prepare_with_block_marks(&embedded, &|id| format!("<a id=\"{}\"></a>", anchor::block_id(id)));
        st.warnings.extend(markdown::export_prep::notices(&rel_to_string(rel)));
        // the definitions that no mark uses, and those that only a mark inside an HTML block uses (EDIT-319)
        st.warnings.extend(markdown::export_prep::take_footnote_notices());
        st.warnings.extend(super::footnote_notes::lost_in_html(raw_of(rel), &rel_to_string(rel)));
        let text = &*prepared;
        let place = &layout.notes[rel];
        let lastmod = crate::note_props::modified(text, secs(vault.file(rel).and_then(|f| f.modified))).map(crate::note_props::format_timestamp);
        // a board's page has its own words as the text and its lanes as the snapshot (SITE-045); the
        // tags in its lanes' queries are not its tags (they could be those of unpublished notes)
        let is_board = boards::is_board(text);
        let intro = if is_board { boards::intro(text) } else { String::new() };
        let tags = if is_board { board_tags(text, &intro) } else { vault.notes[rel].tags.clone() };
        let page = Page { title: &titles[rel], tags: &tags, lastmod };
        let head = front::front_matter(&page, text, &|v| body::flatten_links(&env, rel, v));
        // citations, numbered figures, tables and equations, and the bibliography (SITE-077)
        let thesis = if is_board { None } else { bibliographies.view(vault, rel, text, None) };
        let marked = thesis.as_ref().map(|view| {
            st.warnings.extend(view.warnings(text).into_iter().map(|w| format!("{}: {w}", rel_to_string(rel))));
            super::thesis::apply(view, text)
        });
        st.lang = crate::thesis::Lang::property(text).unwrap_or_default();
        st.source = (own_lines && marked.is_none() && !is_board).then(|| (markdown::front_matter_lines(text), raw_of(rel).to_string()));
        let converted = body::convert(&env, &mut st, rel, if is_board { &intro } else { body_of(marked.as_deref().unwrap_or(text)) });
        if is_board {
            let (snap, warnings) = boards::snapshot(&env, rel);
            board_data.insert(place.content.clone(), snap);
            st.warnings.extend(warnings);
        }
        files.push(OutFile { path: format!("content/{}", place.content), content: Content::Text(format!("{head}{converted}")) });
        notes.push((rel_to_string(rel), place.content.clone()));
    }
    // a folder without a folder note is a section with no text (SITE-041)
    for (dir, place) in &layout.sections {
        if !layout.folder_notes.contains_key(dir) {
            let page = Page { title: &folder_title(dir), tags: &[], lastmod: None };
            files.push(OutFile { path: format!("content/{}", place.content), content: Content::Text(front::front_matter(&page, "", &|v| v.to_string())) });
        }
    }
    files.extend(data_files(&layout, &titles, &st.edges));
    files.push(OutFile { path: "data/boards.json".into(), content: Content::Text(format!("{}\n", serde_json::to_string_pretty(&json!(board_data)).unwrap_or_default())) });
    files.extend(credit_file(&st.credits));
    let media = media_files(vault, &mut st, &mut files);
    files.extend(theme::files(&name, address.as_deref()).into_iter().map(|(path, text)| OutFile { path, content: Content::Text(text) }));
    files.sort_by(|a, b| a.path.cmp(&b.path));
    refuse_stopped(cancel)?;
    Ok(Export { files, notes, media, text_files: shown.files(), links: st.links, plain: st.plain, warnings: st.warnings, empty_because: None })
}

pub const CREDITS_FILE: &str = "data/drawing_credits.json";

impl Export {
    /// Without the line below the drawings that names the makers of their shapes (SHAPE-113): the one place that leaves it out,
    /// for `export site` and for publishing.
    pub fn leave_out_notices(&mut self) {
        self.files.retain(|f| f.path != CREDITS_FILE);
    }
}

/// `data/drawing_credits.json` (SHAPE-113): the line of the makers for the address of each drawing that names any; the theme
/// writes it below the picture as text, which Hugo escapes.
fn credit_file(credits: &BTreeMap<String, Vec<Piece>>) -> Option<OutFile> {
    let part = |p: &Piece| match p {
        Piece::Text(text) => json!({ "text": text }),
        Piece::Address { shown, url, after } => json!({ "shown": shown, "url": url, "after": after }),
    };
    let data: BTreeMap<&String, Vec<Value>> = credits.iter().map(|(url, line)| (url, line.iter().map(part).collect())).collect();
    let text = format!("{}\n", serde_json::to_string_pretty(&json!(data)).unwrap_or_default());
    (!credits.is_empty()).then(|| OutFile { path: CREDITS_FILE.into(), content: Content::Text(text) })
}

/// Adds the pictures, sounds and other files that the pages name to `files`; their paths in the tree.
fn media_files(vault: &Vault, st: &mut State, files: &mut Vec<OutFile>) -> Vec<String> {
    let mut media = Vec::new();
    for rel in &st.vault_media {
        let path = format!("static/{}", body::vault_media_path(rel));
        let abs = vault.abs(rel);
        // a pointer file is no picture: it is not written to the site, with a warning (SYNC-099)
        if let Some(words) = crate::git::lfs::not_downloaded_words(&abs) {
            st.warnings.push(format!("{}: {words}; it is left out of the site", rel_to_string(rel)));
            continue;
        }
        files.push(OutFile { path: path.clone(), content: Content::Copy(abs) });
        media.push(path);
    }
    // the pictures of the drawings that pages embed (SITE-037)
    for (rel, (svg, _)) in &st.drawings {
        let path = format!("static/{}", body::drawing_path(rel));
        files.push(OutFile { path: path.clone(), content: Content::Text(svg.clone()) });
        media.push(path);
    }
    // the pictures of the diagrams that pages hold (MERM-014)
    for (name, (svg, _)) in &st.diagrams {
        let path = format!("static/{}", body::diagram_path(name));
        files.push(OutFile { path: path.clone(), content: Content::Text(svg.clone()) });
        media.push(path);
    }
    for (path, abs) in &st.outside_media {
        let path = format!("static/{path}");
        files.push(OutFile { path: path.clone(), content: Content::Copy(abs.clone()) });
        media.push(path);
    }
    media
}

/// `data/backlinks.json` and `data/graph.json` (SITE-039, SITE-040): the published notes only.
fn data_files(layout: &Layout, titles: &HashMap<PathBuf, String>, edges: &BTreeSet<(PathBuf, PathBuf)>) -> Vec<OutFile> {
    let mut backlinks: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let mut graph_links: BTreeSet<(String, String)> = BTreeSet::new();
    for (from, to) in edges {
        let (Some(a), Some(b)) = (layout.notes.get(from), layout.notes.get(to)) else { continue };
        if a.url == b.url {
            continue;
        }
        let entry = json!({"title": titles[from], "url": a.url});
        let list = backlinks.entry(b.content.clone()).or_default();
        if !list.contains(&entry) {
            list.push(entry);
        }
        graph_links.insert((a.url.clone(), b.url.clone()));
    }
    for list in backlinks.values_mut() {
        list.sort_by_key(|v| (v["title"].as_str().unwrap_or("").to_lowercase(), v["url"].as_str().unwrap_or("").to_string()));
    }
    let mut nodes: Vec<(String, String)> = layout.notes.iter().filter_map(|(rel, p)| titles.get(rel).map(|t| (p.url.clone(), t.clone()))).collect();
    nodes.sort();
    nodes.dedup();
    let graph = json!({
        "nodes": nodes.iter().map(|(url, title)| json!({"id": url, "title": title, "url": url})).collect::<Vec<_>>(),
        "links": graph_links.iter().map(|(a, b)| json!({"source": a, "target": b})).collect::<Vec<_>>(),
    });
    let pretty = |v: &Value| format!("{}\n", serde_json::to_string_pretty(v).unwrap_or_default());
    vec![OutFile { path: "data/backlinks.json".into(), content: Content::Text(pretty(&json!(backlinks))) }, OutFile { path: "data/graph.json".into(), content: Content::Text(pretty(&graph)) }]
}
