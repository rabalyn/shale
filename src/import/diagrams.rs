//! A file that a diagram format claims is imported as that file (EXT-519): a media item, saved in the media folder under its own name and suffix, not an attachment of a note.
//! No add-on is named: `claimed` gives the suffix of the format that opens a file, when one does.

use super::{disguised, file_head, files_item, Item, MediaData, Source, What};
use std::path::{Path, PathBuf};

/// Make diagram items of the files that a format claims, from the "Files" items and the pictures that `items_from_paths` made of them; the other files stay as they are.
/// A program that is called like a diagram stays an attachment (SEC-058).
pub fn diagram_items(items: &mut Vec<Item>, claimed: &dyn Fn(&Path) -> Option<String>) {
    let diagram = |p: &Path| -> Option<String> {
        let suffix = claimed(p)?;
        let name = p.file_name()?.to_string_lossy();
        disguised(&name, &file_head(p)).is_none().then_some(suffix)
    };
    let mut out: Vec<Item> = Vec::new();
    for it in items.drain(..) {
        match it.source {
            Source::Files(paths) => {
                let (found, rest): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(|p| diagram(p).is_some());
                out.extend(found.into_iter().filter_map(|p| diagram(&p).map(|suffix| diagram_item(p, suffix))));
                if !rest.is_empty() {
                    out.push(files_item(rest));
                }
            }
            Source::Media { data: MediaData::Path(p), name, what, how } => match diagram(&p) {
                Some(suffix) => out.push(diagram_item(p, suffix)),
                None => out.push(Item { source: Source::Media { data: MediaData::Path(p), name, what, how }, ..it }),
            },
            source => out.push(Item { source, ..it }),
        }
    }
    *items = out;
}

fn diagram_item(path: PathBuf, suffix: String) -> Item {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Item { source: Source::Media { what: What::Diagram(suffix), name: name.clone(), data: MediaData::Path(path), how: Default::default() }, include: true, title: name, att_on: vec![], already: None, people: vec![], continues: None }
}
