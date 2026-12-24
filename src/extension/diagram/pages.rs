//! The page source of the embeds and the exports over the sessions of the helpers (EXT-362, EXT-388): [`DiagramPages`] is the [`PageSource`] the window hands to
//! [`crate::diagram_embed`]. A fetch is **a session of its own**: `diagram/open` on the bytes the caller has read and digested, `diagram/page` for the page the embed names, the pictures of its
//! items, and `diagram/close` at once, so a helper never keeps a file open for an embed. It blocks the thread it runs on (a job, or the thread of an export), waits on each reply with the
//! caller's `cancelled` (a cancel reaches the helper as `tasks/cancel`, EXT-225) and a long guard against a hang; every call has its own limit besides (EXT-360). The one registry of the formats
//! is the tab's: the window gives it here every time it is made again. Nothing here writes a file: the bytes go to the helper's own input folder.

use super::{DiagramError, Diagrams, Formats, Opened, Opening, Source, Unavailable};
use crate::diagram_embed::{Ask, Claim, Fetched, PageSel, PageSource, Usable};
use crate::i18n::{tr, tr_args};
use shale_source_protocol::{DisplayPage, Picture, PictureMedia, MAX_PICTURE_BYTES};
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// How long a reply may take before the call is given up: a guard against a hang, much longer than the 10 seconds a call has (EXT-360).
const GIVE_UP: Duration = Duration::from_secs(60);

/// The most picture files of one page that are asked for.
const MAX_PICTURE_FILES: usize = 256;

/// The picture files of `page` that are asked for, each once: at most [`MAX_PICTURE_FILES`] and, by the sizes the page names, at most `budget` bytes together (EXT-360; the
/// host of the helper's answers holds each to its size). A file that does not fit is not asked for and is painted as failed.
pub fn wanted_pictures(page: &DisplayPage, budget: u64) -> Vec<&Picture> {
    let mut out: Vec<&Picture> = Vec::new();
    let mut seen = HashSet::new();
    let mut left = budget;
    for pic in page.items.iter().filter_map(|i| i.picture.as_ref()) {
        if out.len() < MAX_PICTURE_FILES && seen.insert(pic.file.as_str()) && pic.bytes <= left {
            left -= pic.bytes;
            out.push(pic);
        }
    }
    out
}

pub struct DiagramPages {
    diagrams: Arc<Diagrams>,
    formats: RwLock<Arc<Formats>>,
    /// A helper turned out not to speak the feature: the registry of the formats is out of date and the window makes it again.
    stale: AtomicBool,
}

impl DiagramPages {
    pub fn new(diagrams: Arc<Diagrams>, formats: Arc<Formats>) -> DiagramPages {
        DiagramPages { diagrams, formats: RwLock::new(formats), stale: AtomicBool::new(false) }
    }

    /// The registry of the formats as it is now.
    pub fn set_formats(&self, formats: Arc<Formats>) {
        *self.formats.write().unwrap_or_else(|e| e.into_inner()) = formats;
    }

    /// Whether the registry is out of date (once).
    pub fn take_stale(&self) -> bool {
        self.stale.swap(false, Ordering::SeqCst)
    }

    fn formats(&self) -> Arc<Formats> {
        Arc::clone(&self.formats.read().unwrap_or_else(|e| e.into_inner()))
    }

    /// The words of an error; one that says the add-on lacks the feature also says the registry is old.
    fn said(&self, e: DiagramError) -> String {
        if matches!(e, DiagramError::Feature(_)) {
            self.stale.store(true, Ordering::SeqCst);
        }
        e.to_string()
    }
}

/// The first page whose name is `name`, both compared without the spaces around them (the name of a link is trimmed, a page may be called "Plan "): the one rule of the embeds and of the links.
pub fn find_page<'a>(opened: &'a Opened, name: &str) -> Option<&'a shale_source_protocol::DiagramPageInfo> {
    opened.pages.iter().find(|p| p.name.trim() == name.trim())
}

/// The id of the page `sel` names: the first, or the first whose name is the name.
fn pick(opened: &Opened, sel: &PageSel) -> Result<String, String> {
    let page = match sel {
        PageSel::First => opened.pages.first().ok_or_else(|| tr("diagram-no-pages"))?,
        PageSel::Named(name) => find_page(opened, name).ok_or_else(|| tr_args("diagram-embed-no-page", &[("name", name.as_str())]))?,
    };
    Ok(page.id.clone())
}

impl PageSource for DiagramPages {
    fn claim(&self, rel: &Path) -> Claim {
        let formats = self.formats();
        if let Some(found) = formats.format_for(rel) {
            return Claim::Usable(Usable { addon: found.format.addon.clone(), version: found.format.version.clone(), max_bytes: found.format.decl.limits.max_bytes });
        }
        match formats.unavailable_for(rel) {
            None => Claim::Unclaimed,
            Some(Unavailable::Off { addon_name, .. }) => Claim::Unavailable(tr_args("diagram-note-off", &[("name", addon_name.as_str())])),
            Some(Unavailable::Disabled { addon_name, why, .. }) => Claim::Unavailable(tr_args("diagram-note-disabled", &[("name", addon_name.as_str()), ("why", why.as_str())])),
        }
    }

    fn fetch(&self, ask: &Ask, cancelled: &dyn Fn() -> bool) -> Result<Fetched, String> {
        let formats = self.formats();
        let found = formats.format_for(&ask.rel).ok_or_else(|| tr("diagram-no-addon"))?;
        let Opening { session, mut reply } = self.diagrams.open(found, Source::Bytes(ask.bytes.as_ref().clone()));
        let opened = reply.wait(cancelled, GIVE_UP).map_err(|e| self.said(e))?;
        let id = pick(&opened, &ask.page)?;
        let page = session.page(&id).wait(cancelled, GIVE_UP).map(|read| read.page).map_err(|e| self.said(e))?;
        // every picture is asked for at once; one that cannot be had is left out (it is painted as failed), the page is still there
        let mut files: Vec<(String, PictureMedia, _)> = Vec::new();
        for pic in wanted_pictures(&page, MAX_PICTURE_BYTES) {
            files.push((pic.file.clone(), pic.media.clone(), session.picture(&pic.file, pic.bytes)));
        }
        let mut pictures = Vec::new();
        for (file, media, mut reply) in files {
            if let Ok(bytes) = reply.wait(cancelled, GIVE_UP) {
                pictures.push((file, media, bytes));
            } else if cancelled() {
                return Err(tr("diagram-embed-cancelled"));
            }
        }
        session.close();
        Ok(Fetched { page, pictures })
    }
}
