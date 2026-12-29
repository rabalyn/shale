//! Where the page of a diagram file comes from (EXT-362, EXT-388): a [`PageSource`] that the shell hands to this module. The module is shared, so it cannot name the extension host (which is a
//! feature), and no add-on is named anywhere in it: the source says whether a usable format claims a file ([`Claim`]) and gets the page (`fetch`: open a session in the helper, read the
//! page and its pictures, close it at once). `fetch` blocks, so it is only ever called on a thread that is not the window's.

use shale_source_protocol::{DisplayPage, PictureMedia};
use std::path::Path;
use std::sync::Arc;

/// Which page of a file an embed shows: `![[x.drawio]]` the first, `![[x.drawio#Page name]]` the first page of that name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PageSel {
    #[default]
    First,
    Named(String),
}

impl PageSel {
    /// The page the part after `#` of an embed names (none, or only spaces: the first page).
    pub fn of(heading: Option<&str>) -> PageSel {
        // `#height=300` asks for a size (LINK-088), it names no page of the diagram
        match heading.map(str::trim).filter(|h| !h.is_empty() && !h.to_ascii_lowercase().starts_with("height=")) {
            Some(name) => PageSel::Named(name.to_string()),
            None => PageSel::First,
        }
    }
}

/// A format that opens the file now: the add-on and its version are what a cached page is keyed by (EXT-362), the limit is the format's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Usable {
    pub addon: String,
    pub version: String,
    /// The most bytes of the file (EXT-360).
    pub max_bytes: u64,
}

/// What the formats of the add-ons say about a file name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Claim {
    /// No add-on claims the suffix: the file is what it always was (a picture by its last suffix, any other file an unknown one).
    Unclaimed,
    /// A usable format opens it.
    Usable(Usable),
    /// An add-on claims it and cannot open it now (switched off, or its helper lacks the feature, EXT-365): the sentence says so.
    Unavailable(String),
}

/// What a fetch is told.
pub struct Ask {
    /// The file's path in the vault (the format is told by its suffix).
    pub rel: std::path::PathBuf,
    /// The bytes of the file, read once by the caller, which has digested them for its cache.
    pub bytes: Arc<Vec<u8>>,
    pub page: PageSel,
}

/// A page the helper made, and the pictures its items name (each file once, as the helper left it, not yet checked).
pub struct Fetched {
    pub page: DisplayPage,
    pub pictures: Vec<(String, PictureMedia, Vec<u8>)>,
}

/// The shell's side: the registry of the formats and the sessions of the helpers.
pub trait PageSource: Send + Sync {
    /// Whether a format opens `rel` (a cheap look at the name, no file is read).
    fn claim(&self, rel: &Path) -> Claim;

    /// Opens a session on `ask.bytes`, reads the page `ask.page` and its pictures and closes the session at once. `cancelled` is looked at between the calls and ends them (EXT-225). The
    /// error is a sentence for the person. **Blocks:** never on the window's thread.
    fn fetch(&self, ask: &Ask, cancelled: &dyn Fn() -> bool) -> Result<Fetched, String>;
}

#[cfg(test)]
mod view_option_tests {
    use super::PageSel;

    // spec: LINK-088
    #[test]
    fn link_088_a_height_names_no_page_of_a_diagram() {
        assert_eq!(PageSel::of(Some("height=300")), PageSel::First);
        assert_eq!(PageSel::of(Some("Page-2")), PageSel::Named("Page-2".into()));
    }
}
