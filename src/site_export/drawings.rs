//! A drawing for the site holds back what the site holds back (SITE-108, SITE-106, SITE-037): the file of a picture inside a drawing is read only after it
//! passed the privacy test every other file passes (`privacy_refusal`), and the file card of a canvas, which Obsidian writes with the path of the note as
//! its text, names no note or file that is not published. What is held back is said in the warnings of the publish summary (the drawing, the file),
//! never in a file of the site.

use super::body::{drawing_href, Env};
use super::svg;
use crate::drawing::{self, Element, Scene};
use crate::markdown::export_scope::{FILE_NOT_AVAILABLE, NOT_AVAILABLE};
use crate::markdown::{self, LinkSpan};
use crate::media::outside::Outside;
use crate::publish_rules::files::privacy_refusal;
use crate::shapes::makers::Drawn;
use crate::vault::{rel_to_string, Shown};
use std::cell::RefCell;
use std::path::Path;

/// What the site says of a picture or a card that it holds back: the drawing, what was held back and why. Each once.
type Said = RefCell<Vec<String>>;

/// The SVG picture of the drawing `rel`, its size and whose shapes it shows, or why it cannot be drawn; what was held back is added to `warnings`.
pub(super) fn draw(env: &Env, rel: &Path, warnings: &mut Vec<String>) -> Result<(String, (u32, u32), Drawn), String> {
    let mut scene = Scene::read_file(&env.vault.abs(rel))?;
    let said = Said::default();
    hold_back_cards(env, &mut scene, rel, &said);
    // (after the cards: the size is that of the picture, with the words the cards have now)
    let size = svg::size(&scene).ok_or("it is empty")?;
    let pictures = drawing::pictures::images_where(&scene, env.vault, rel, &|shown| picture_allowed(env, rel, shown, &said));
    let svg = svg::scene_svg(&scene, &pictures, &|link| drawing_href(env, rel, link)).ok_or("it is empty")?;
    for w in said.into_inner() {
        if !warnings.contains(&w) {
            warnings.push(w);
        }
    }
    Ok((svg, size, Drawn(drawing::board::maker_marks(&scene))))
}

/// Whether the file a picture names may be read for the site: a file of the vault passes the privacy test (SITE-106), a file from outside the vault only
/// when Settings → Add-ons → Publishing allows those files (SITE-096). A file that is not found is nothing to hold back.
fn picture_allowed(env: &Env, drawing: &Path, shown: &Shown, said: &Said) -> bool {
    let (name, why) = match shown {
        Shown::Vault(rel) => (rel_to_string(rel), privacy_refusal(env.private_files, rel)),
        Shown::Outside(Outside::Found { abs, .. }) => {
            let name = abs.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            (name, (!env.outside_media && !crate::web_images::is_cache_file(abs)).then_some("files from outside the vault are only published when Settings → Add-ons → Publishing says so"))
        }
        _ => return true,
    };
    match why {
        Some(why) => {
            said.borrow_mut().push(format!("{}: the picture {name} is not published: {why}", rel_to_string(drawing)));
            false
        }
        None => true,
    }
}

/// The words of a file card and whether it keeps its link: a note that is published is its title (with the heading the card names), any other
/// note or file, one that is missing or ambiguous too, is one phrase that tells nothing of it (SITE-106).
fn card_words(env: &Env, drawing: &Path, link: &str, said: &Said) -> (String, bool) {
    let span: Option<LinkSpan> = markdown::find_links(link).into_iter().next();
    let note = span.as_ref().filter(|l| !l.target.is_empty() && env.vault.ambiguity(&l.target, Some(drawing)).is_none()).and_then(|l| env.vault.resolve(&l.target, Some(drawing))).filter(|n| env.layout.notes.contains_key(n));
    match (span, note) {
        (Some(l), Some(note)) => {
            let title = env.titles.get(&note).cloned().unwrap_or_default();
            let words = match l.heading.filter(|h| !h.starts_with('^')) {
                Some(h) => format!("{title} > {h}"),
                None => title,
            };
            (words, true)
        }
        (span, _) => {
            let target = span.map(|l| l.target).unwrap_or_default();
            said.borrow_mut().push(format!("{}: the card {target} is not published", rel_to_string(drawing)));
            ((if markdown::transclusion::names_a_note(&target) { NOT_AVAILABLE } else { FILE_NOT_AVAILABLE }).to_string(), false)
        }
    }
}

/// The space between the edge of a card and its words.
const CARD_PAD: f64 = 8.0;

/// Give the label of a card its new words, in a box as wide as the card (the old one was as wide as the old text, so longer words would break into
/// many short lines), in the middle of it. `[x, y, w, h]` is the box of the card; a narrow one keeps the width of the label.
fn set_label(label: &mut Element, words: String, [x, y, w, h]: [f64; 4]) {
    let size = label.font_size.unwrap_or(20.0);
    if w > 8.0 * CARD_PAD {
        label.x = x + CARD_PAD;
        label.width = w - 2.0 * CARD_PAD;
        // (a rough count of the lines, as the canvas reader has for the width of a text)
        let lines = (words.chars().count() as f64 * size * 0.55 / label.width).ceil().max(1.0);
        label.height = lines * size * 1.25;
        label.y = y + (h - label.height) / 2.0;
    }
    label.extra.insert("originalText".into(), serde_json::json!(words));
    label.text = Some(words);
}

/// The file cards of the scene (a shape whose `link` is a wiki link and whose label is that link, as Obsidian's canvas and a converted canvas have them)
/// get the words of [`card_words`]; a card that is not published loses its link. A link and a text that a person typed (a label with other words, a text
/// element) are not touched (SITE-007).
fn hold_back_cards(env: &Env, scene: &mut Scene, drawing: &Path, said: &Said) {
    let cards: Vec<(String, String, [f64; 4])> = scene
        .live()
        .filter_map(|e| {
            let link = e.extra.get("link")?.as_str()?.trim();
            (link.starts_with("[[") && link.ends_with("]]")).then(|| (e.id.clone(), link.to_string(), [e.x, e.y, e.width, e.height]))
        })
        .collect();
    for (id, link, area) in cards {
        let label = scene.elements.iter().position(|t| !t.is_deleted && t.kind == "text" && t.extra.get("containerId").and_then(|v| v.as_str()) == Some(id.as_str()) && t.text.as_deref().map(str::trim) == Some(link.as_str()));
        let Some(label) = label else { continue };
        let (words, published) = card_words(env, drawing, &link, said);
        set_label(&mut scene.elements[label], words, area);
        if !published {
            if let Some(card) = scene.elements.iter_mut().find(|e| e.id == id) {
                card.extra.remove("link");
            }
        }
    }
}
