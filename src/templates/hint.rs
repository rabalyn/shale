//! The hints that the menu of new notes ends with (TPL-026, TPL-054): a line that says a group of templates is there
//! when something is set up, and opens the place where that is done. [`offered`] is the one function that says which hints
//! the vault shows; the add-on index's version (EXT-130) replaces it, and nothing else of the menu changes.

use std::path::Path;

/// Where a hint leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    /// Settings → Publishing, at the switch of the XWiki export
    XwikiExport,
}

/// One hint: a stable id (what "do not show again" keeps, per device), the text of its line and where it leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub id: String,
    pub label: String,
    pub opens: Opens,
}

/// The id of the XWiki hint.
pub const XWIKI_ID: &str = "xwiki-templates";

/// The hints for the vault at `root`: while its XWiki export is off, the one for the XWiki templates (TPL-054).
pub fn offered(root: &Path) -> Vec<Hint> {
    if super::xwiki_set::export_on(root) {
        return vec![];
    }
    vec![Hint { id: XWIKI_ID.into(), label: "XWiki templates: set up the XWiki export…".into(), opens: Opens::XwikiExport }]
}
