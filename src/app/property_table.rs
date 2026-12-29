//! The one table of the properties Shale reads (EDIT-485): what each feature declares, put together here in the shell, so that the
//! lists of completions know no feature (ADR-0090). A new `PROPERTIES` is added here; `tests/property_keys.rs` checks it.

use crate::property_doc::Property;

/// In the order the names are offered in.
pub(crate) const ALL: &[&[Property]] = &[
    crate::markdown::PROPERTIES,
    crate::note_types::known::PROPERTIES,
    crate::people::groups::model::PROPERTIES,
    crate::people::colour::PROPERTIES,
    crate::pdf::export::PROPERTIES,
    crate::pdf::book::PROPERTIES,
    crate::board::file::PROPERTIES,
    crate::properties::PROPERTIES,
    crate::publish_rules::rules::PROPERTIES,
    crate::thread::PROPERTIES,
    crate::chat::archive::notes::PROPERTIES,
    crate::forge::follow::PROPERTIES,
    crate::contacts::engine::PROPERTIES,
    crate::gitsync::people_merge::PROPERTIES,
];
