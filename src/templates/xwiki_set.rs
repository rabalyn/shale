//! The office's five XWiki templates as Markdown (TPL-050 to TPL-053, ADR-0068 decision 8): data inside the program until
//! the XWiki export is an add-on (#810), then the add-on's package. Each sets its `xwiki-layout:` (XWIKI-073); the layouts
//! are the writer's (`xwiki_export::layout`), so a note made from one pushes as the page of the office's template.

use super::source::{Item, Needs};
use std::path::Path;

/// The group of the set in the menus.
pub const GROUP: &str = "XWiki";

/// The five templates: `xwiki/<id>` (the id is the layout's name), the group, the text.
pub(super) const SET: &[Item] = &[
    ("xwiki/encyclopedia", GROUP, include_str!("../../assets/templates/xwiki/encyclopedia.md"), Needs::XwikiExport),
    ("xwiki/minutes", GROUP, include_str!("../../assets/templates/xwiki/minutes.md"), Needs::XwikiExport),
    ("xwiki/article", GROUP, include_str!("../../assets/templates/xwiki/article.md"), Needs::XwikiExport),
    ("xwiki/simple", GROUP, include_str!("../../assets/templates/xwiki/simple.md"), Needs::XwikiExport),
    ("xwiki/techdoc", GROUP, include_str!("../../assets/templates/xwiki/techdoc.md"), Needs::XwikiExport),
];

/// Is the XWiki export switched on in the vault at `root` (`xwiki.enabled` of `.shale/settings.json`, XWIKI-040)? Reads the
/// file as it is and changes nothing; a file that is missing or cannot be read says no.
pub fn export_on(root: &Path) -> bool {
    let bytes = crate::fsutil::read(crate::vault_state::VaultData::settings_path(root)).unwrap_or_default();
    serde_json::from_slice::<serde_json::Value>(&bytes).ok().and_then(|v| v.pointer("/xwiki/enabled").and_then(serde_json::Value::as_bool)).unwrap_or(false)
}
