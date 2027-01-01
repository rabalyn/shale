//! Planning the pictures, drawings, PDFs, players and boxes that stand in place of embed links (EDIT-052, EDIT-053, MEDIA-016,
//! EDIT-144, EDIT-176, EDIT-205): what each is, how high its row is, and what the text box has to leave room for.

use super::{file_name_of, format, line_height_at, lines_overlap, Art, NoteEditor};
use crate::markdown::LinkSpan;
use crate::vault::Vault;
use eframe::egui::{Ui, Vec2};
use std::ops::Range;
use std::path::Path;

/// An embed that is drawn in place of its link: the link's range, the height of its row, what is drawn and its size.
pub(super) type Image = (Range<usize>, f32, Art, Vec2);

/// Whether a new width in its link changes how large `art` is drawn: a picture or a video.
pub(super) fn resizable(art: &Art) -> bool {
    matches!(art, Art::Tex(_)) || matches!(art, Art::Audio(abs) if crate::media::is_video(abs))
}

/// What a frame plans to draw in place of embed links.
#[derive(Default)]
pub(super) struct Embeds {
    pub images: Vec<Image>,
    /// the embeds of files outside the vault, and whether the file is there (their captions say "not synced" and offer
    /// "Copy into the vault", MEDIA-021, MEDIA-023)
    pub outside_embeds: Vec<(Range<usize>, bool)>,
    /// the image each carousel shows (none: the cursor is in it, its lines are raw, EDIT-144)
    pub car_shown: Vec<Option<usize>>,
    /// the embed of the image each carousel shows, and the carousel's number
    pub car_links: Vec<(Range<usize>, usize)>,
    /// when a new width was asked for by a key: the pictures and videos that show their link because the cursor is on it,
    /// with the width they are drawn at otherwise (EDIT-052)
    pub as_text: Vec<(Range<usize>, f32)>,
}

/// What planning the embeds of a frame reads.
#[derive(Clone, Copy)]
pub(super) struct EmbedCx<'a> {
    pub text: &'a str,
    pub vault: &'a Vault,
    pub rel: &'a Path,
    /// the raw lines of the preview
    pub preview: &'a Option<Range<usize>>,
    pub fold: &'a crate::fold_ui::Frame,
    pub cars: &'a [crate::carousel::Carousel],
    /// the links of the blocks of the slice, in the bytes of the note
    pub links: &'a [(LinkSpan, bool)],
    /// the line of the note the slice starts at
    pub base_line: usize,
    pub base_size: f32,
    pub caption_h: f32,
    pub max_w: f32,
    /// the first byte of the note that is in the text box: the embeds before it are not planned
    pub base_byte: usize,
    /// the byte the text box ends at (`usize::MAX`: the end of the note): the embeds after it are not planned
    pub base_end: usize,
}

impl NoteEditor {
    /// The embeds of the text that are shown in place of their links: pictures, drawings, PDFs, players, text files,
    /// the slides of carousels and the images from the web.
    pub(super) fn plan_embeds(&mut self, ui: &Ui, cx: &EmbedCx) -> Embeds {
        let EmbedCx { text, preview, fold, cars, caption_h, max_w, base_byte, base_end, .. } = *cx;
        let mut images: Vec<Image> = Vec::new();
        let mut outside_embeds: Vec<(Range<usize>, bool)> = Vec::new();
        let mut car_links: Vec<(Range<usize>, usize)> = Vec::new();
        let mut as_text: Vec<(Range<usize>, f32)> = Vec::new();
        let focused = ui.ctx().memory(|m| m.has_focus(self.id));
        let sel = self.selection_in(ui.ctx(), text);
        // a carousel shows one of its images; the cursor in it makes all its lines raw (EDIT-144)
        let car_shown: Vec<Option<usize>> = cars
            .iter()
            .enumerate()
            .map(|(k, c)| {
                let bytes = crate::table::byte_range(text, &c.lines);
                let raw = preview.as_ref().is_some_and(|r| lines_overlap(&c.lines, r)) || (focused && sel.as_ref().is_some_and(|s| s.start <= bytes.end && s.end >= bytes.start));
                (!raw).then(|| self.embeds.carousel.get(&k).copied().unwrap_or(0).min(c.slides.len() - 1))
            })
            .collect();
        for (l, ok) in cx.links.iter().filter(|(l, _)| l.range.start >= base_byte && l.range.end <= base_end) {
            if !l.embed {
                continue;
            }
            let inside = focused && sel.as_ref().is_some_and(|s| s.start <= super::cite::caret_end(text, l.range.clone()) && s.end >= l.range.start);
            let line = cx.base_line + text[base_byte..l.range.start].matches('\n').count();
            let raw_line = preview.as_ref().is_some_and(|r| r.contains(&line));
            if fold.view.is_hidden(line) {
                continue;
            }
            if inside || raw_line {
                if *ok && self.width_step.is_some() {
                    as_text.extend(self.width_when_drawn(ui, cx, l));
                }
                continue;
            }
            let slide_of = cars.iter().enumerate().find_map(|(k, c)| c.slides.iter().position(|s| s.line == line).map(|n| (k, n)));
            if let Some((k, n)) = slide_of {
                match car_shown[k] {
                    None => continue,
                    Some(shown) if shown != n => {
                        images.push((l.range.clone(), 0.0, Art::Hidden, Vec2::ZERO));
                        continue;
                    }
                    Some(_) => {
                        car_links.push((l.range.clone(), k));
                        if !*ok {
                            let size = crate::embed_size::not_downloaded(max_w);
                            images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Notice(format!("{} is not in the vault.", l.target)), size));
                            continue;
                        }
                    }
                }
            }
            if !*ok {
                continue;
            }
            self.plan_file_embed(ui, cx, l, slide_of, (&mut images, &mut outside_embeds));
        }
        self.plan_web_images(ui, cx, (focused, &sel), &mut images);
        // a shown slide with nothing to draw (a note, a file the editor has no preview of, a PDF still rendering) is a strip that names
        // the file, so its buttons stay (EDIT-208)
        for (c, shown) in cars.iter().zip(&car_shown) {
            let Some(slide) = shown.map(|n| &c.slides[n]) else { continue };
            let found = cx.links.iter().find(|(l, _)| l.embed && cx.base_line + text[base_byte..l.range.start].matches('\n').count() == slide.line);
            if let Some((l, _)) = found.filter(|(l, _)| car_links.iter().any(|(r, _)| *r == l.range) && !images.iter().any(|i| i.0 == l.range)) {
                let size = crate::embed_size::not_downloaded(max_w);
                images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Notice(format!("{} can't be shown here", slide.target)), size));
            }
        }
        Embeds { images, outside_embeds, car_shown, car_links, as_text }
    }

    /// The width the picture or video of `l` has when it is drawn in place of its link: none for anything else.
    fn width_when_drawn(&self, ui: &Ui, cx: &EmbedCx, l: &LinkSpan) -> Option<(Range<usize>, f32)> {
        let (mut images, mut outside) = (Vec::new(), Vec::new());
        self.plan_file_embed(ui, cx, l, None, (&mut images, &mut outside));
        let (range, _, art, size) = images.pop()?;
        resizable(&art).then_some((range, size.x))
    }

    /// The embed `l` of a file (a picture, a drawing, a player, a PDF or lines of a text file), alone or as a slide of a carousel.
    fn plan_file_embed(&self, ui: &Ui, cx: &EmbedCx, l: &LinkSpan, slide_of: Option<(usize, usize)>, (images, outside_embeds): (&mut Vec<Image>, &mut Vec<(Range<usize>, bool)>)) {
        let EmbedCx { text, vault, rel, base_size, caption_h, max_w, .. } = *cx;
        let shown = vault.look_media(ui.ctx(), &l.target, Some(rel));
        let outside = matches!(shown, crate::vault::Shown::Outside(_) | crate::vault::Shown::Checking { .. });
        if outside {
            outside_embeds.push((l.range.clone(), matches!(shown, crate::vault::Shown::Outside(crate::media::outside::Outside::Found { .. }))));
        }
        let Some((p, abs)) = shown.file(vault) else {
            // a quiet strip while the file is looked for, the reason when it is not there (MEDIA-016, MEDIA-024)
            let art = match (shown.notice(), shown.checking()) {
                (Some(text), _) => Some(Art::Notice(text)),
                (None, Some(abs)) => Some(Art::Loading(file_name_of(abs), false)),
                (None, None) => None,
            };
            if let Some(art) = art {
                let size = crate::embed_size::not_downloaded(max_w);
                images.push((l.range.clone(), size.y + 6.0 + caption_h, art, size));
            }
            return;
        };
        // the width the link asks for, or the one a drag is giving it right now
        let dragged = self.embeds.dragging(l.range.start);
        let asked = dragged.or(l.embed_width());
        // the height of `|300x200` counts until a drag gives the width a new value (EDIT-165)
        let asked_h = l.embed_ask().height.filter(|_| dragged.is_none());
        // a file that a usable format of an add-on claims (`![[x.drawio#Page|300]]`, also `a.x.svg`) is a diagram: the longest suffix decides (EXT-388)
        if diagram_embed(ui.ctx(), cx, l, (&p, &abs), ((asked, asked_h), &mut *images)) {
            return;
        }
        if crate::media::is_image(&p) {
            if self.media.notice(ui.ctx(), &abs).is_some() && !outside {
                let size = crate::embed_size::not_downloaded(max_w);
                images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Download(abs.clone()), size));
                return;
            }
            // a small size in the link, with text around the embed: an icon of the line (EDIT-191)
            let line = line_height_at(text, l.range.start, base_size);
            let in_line = slide_of.is_none() && dragged.is_none() && crate::reader::embed_is_in_a_line(text, &l.range);
            let icon = |natural: Vec2| in_line.then(|| crate::embed_size::inline_size(natural, asked, asked_h, line)).flatten();
            match crate::media::picture(ui.ctx(), &abs) {
                crate::media::look::Pic::Ready(tex) if icon(tex.size_vec2()).is_some() => {
                    let size = icon(tex.size_vec2()).unwrap_or_default();
                    images.push((l.range.clone(), format::inline_mark(size.x, crate::embed_size::inline_row_extra(size, line)), Art::Inline(Some(tex)), size));
                }
                crate::media::look::Pic::Loading(Some(natural)) if icon(natural).is_some() => {
                    let size = icon(natural).unwrap_or_default();
                    images.push((l.range.clone(), format::inline_mark(size.x, crate::embed_size::inline_row_extra(size, line)), Art::Inline(None), size));
                }
                crate::media::look::Pic::Ready(tex) => {
                    let size = crate::embed_size::picture_asked(tex.size_vec2(), asked, asked_h, max_w);
                    images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Tex(tex), size));
                }
                // a size read from the header gives the placeholder the picture's own size, else the strip of the other placeholders (MEDIA-024, MEDIA-029)
                crate::media::look::Pic::Loading(known) => {
                    let size = known.map_or_else(|| crate::embed_size::not_downloaded(max_w), |natural| crate::embed_size::picture_asked(natural, asked, asked_h, max_w));
                    images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Loading(file_name_of(&abs), known.is_some()), size));
                }
                crate::media::look::Pic::Broken if slide_of.is_some() => {
                    let size = crate::embed_size::not_downloaded(max_w);
                    images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Notice("This picture can't be shown (unsupported or damaged file).".to_string()), size));
                }
                crate::media::look::Pic::Broken => {}
            }
        } else if crate::drawing::excalidraw_md::is_drawing_path(&p) {
            let Some(scene) = crate::reader::scene_cached(ui.ctx(), &abs) else { return };
            let Some(b) = scene.bounds() else { return };
            let b = b.expand(20.0);
            let size = crate::embed_size::drawing(Vec2::new(b.width(), b.height()), max_w);
            images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Scene(scene, p.clone()), size));
        } else if crate::media::is_media(&p) {
            let size = crate::media::widget::card_size(&abs, max_w, asked);
            images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Audio(abs.clone()), size));
        } else if crate::pdf::view::is_pdf(&p) {
            // still a Git LFS pointer: the "Download" strip, as for a picture (SYNC-099)
            if self.media.notice(ui.ctx(), &abs).is_some() && !outside {
                let size = crate::embed_size::not_downloaded(max_w);
                images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Download(abs.clone()), size));
                return;
            }
            // the page of `#page=3` (the last one when the file has fewer), and the height of `#height=400` (PDF-045)
            let ask = l.embed_ask();
            match crate::pdf::view::pdf_pages(ui.ctx(), &abs, crate::pdf::view::Which::of(ask.page, 1)) {
                crate::pdf::view::PdfState::Ready { pages, total, .. } if !pages.is_empty() => {
                    // only the asked page is rendered, so it is the only one there is
                    let page = pages[0].clone();
                    let size = crate::embed_size::pdf_page_asked(page.size_vec2(), max_w, ask.height);
                    images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Pdf(page, total), size));
                }
                // no page could be drawn within the limits of one document: a line says so (PDF-048)
                crate::pdf::view::PdfState::Ready { pages, first, total, stopped: Some(why) } if pages.is_empty() => {
                    let size = crate::embed_size::not_downloaded(max_w);
                    images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Notice(crate::pdf::view::stopped_line(why, total - first)), size));
                }
                crate::pdf::view::PdfState::Loading => ui.ctx().request_repaint_after(std::time::Duration::from_millis(100)),
                _ => {}
            }
        } else if let Some(embed) = (slide_of.is_some() || !crate::reader::embed_is_in_a_line(text, &l.range)).then(|| crate::text_view::embed::prepare(vault, rel, &l.target, l.heading.as_deref())).flatten() {
            // the lines of a text file, alone on their line (EDIT-205)
            match embed {
                crate::text_view::embed::Embed::Code(code) => {
                    let h = crate::text_view::paint::block_height(ui.ctx(), &code, base_size * 0.9);
                    images.push((l.range.clone(), h + 6.0 + caption_h, Art::Code(code), Vec2::new(max_w, h)));
                }
                crate::text_view::embed::Embed::Notice(words) => {
                    let size = crate::embed_size::not_downloaded(max_w);
                    images.push((l.range.clone(), size.y + 6.0 + caption_h, Art::Notice(words), size));
                }
            }
        }
    }

    /// The images from the web alone in their line (#741, EDIT-176).
    fn plan_web_images(&mut self, ui: &Ui, cx: &EmbedCx, (focused, sel): (bool, &Option<Range<usize>>), images: &mut Vec<Image>) {
        let EmbedCx { text, preview, fold, max_w, base_byte, base_end, .. } = *cx;
        let window = base_byte..base_end.min(text.len());
        let web_images = if text[window.clone()].contains("](http") { crate::web_images::images_in(text, &self.win.web_links(text, window)) } else { Vec::new() };
        let (mut line, mut counted) = (cx.base_line, base_byte);
        for w in web_images {
            // the images come in the order of the text: the lines are counted from the one before
            line += text.as_bytes()[counted..w.range.start].iter().filter(|b| **b == b'\n').count();
            counted = w.range.start;
            if w.range.start < base_byte || w.range.end > base_end {
                continue;
            }
            let inside = focused && sel.as_ref().is_some_and(|s| s.start <= w.range.end && s.end >= w.range.start);
            let (from, to) = (text[..w.range.start].rfind('\n').map_or(0, |p| p + 1), text[w.range.start..].find('\n').map_or(text.len(), |p| w.range.start + p));
            if inside || preview.as_ref().is_some_and(|r| r.contains(&line)) || fold.view.is_hidden(line) || text[from..to].trim() != &text[w.range.clone()] {
                continue;
            }
            let strip = crate::embed_size::not_downloaded(max_w);
            let (art, size) = match crate::web_images::look(ui.ctx(), &w.url) {
                crate::web_images::Web::Click => {
                    let host = crate::web_images::host_of(&w.url);
                    let words = if w.alt.is_empty() { format!("Click to load the image from {host}") } else { format!("Click to load the image “{}” from {host}", w.alt) };
                    (Art::WebClick(w.url.clone(), words), strip)
                }
                crate::web_images::Web::Loading => (Art::Loading(crate::web_images::host_of(&w.url), false), strip),
                crate::web_images::Web::Failed(why) => (Art::Notice(why), strip),
                crate::web_images::Web::Ready(abs) => match crate::media::picture(ui.ctx(), &abs) {
                    crate::media::look::Pic::Ready(tex) => {
                        let size = crate::embed_size::picture_asked(tex.size_vec2(), None, None, max_w);
                        (Art::Web(tex), size)
                    }
                    crate::media::look::Pic::Loading(_) => (Art::Loading(crate::web_images::host_of(&w.url), false), strip),
                    crate::media::look::Pic::Broken => (Art::Notice("This picture can't be shown (unsupported or damaged file).".to_string()), strip),
                },
            };
            images.push((w.range.clone(), size.y + 6.0, art, size));
        }
    }
}

/// The embed of a file an add-on's format claims (EXT-388): the page painted from its display list at the size the link asks for, a strip while it is on its way, a sentence when it cannot be
/// shown, pushed to `images`. Nothing is read here: the service answers from memory. The editor asks for **every embed of the text it plans** (a note that is not sliced has all of its embeds planned, `base_end` is `usize::MAX`) and has no position at hand to tell the screen from the rest, so the queue (16), the running limit (2) and the bound on the pages held keep the work down. False when no usable
/// format claims the file (it is what it always was), and when an add-on claims it and cannot open it now only the reason is shown (EXT-365), for a file that has no other meaning.
fn diagram_embed(ctx: &eframe::egui::Context, cx: &EmbedCx, l: &LinkSpan, (rel, abs): (&Path, &Path), ((width, height), images): ((Option<f32>, Option<f32>), &mut Vec<Image>)) -> bool {
    use crate::diagram_embed::{face, Face, Place};
    let EmbedCx { vault, max_w, caption_h, .. } = *cx;
    let stamp = vault.file(rel).and_then(|f| f.modified);
    let place = Place { rel, abs, stamp, heading: l.heading.as_deref(), width, height, max_w, visible: true };
    let strip = || crate::embed_size::not_downloaded(max_w);
    let Some(shown) = face(ctx, &place) else { return false };
    let (art, size) = match shown {
        Face::Page(held, size) => (Art::Diagram(held), size),
        Face::Loading => (Art::Loading(file_name_of(abs), false), strip()),
        Face::Notice(words) => (Art::Notice(words), strip()),
        Face::Unavailable(_) if crate::media::media_kind(rel).is_some() || vault.file(rel).is_some_and(|f| f.kind == crate::vault::FileKind::Text) => return false,
        Face::Unavailable(words) => (Art::Notice(words), strip()),
    };
    images.push((l.range.clone(), size.y + 6.0 + caption_h, art, size));
    true
}
