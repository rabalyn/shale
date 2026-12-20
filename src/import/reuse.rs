//! What the Import dialog's job looks for in the vault before the import (IMP-101, #1531): the files and bytes that the import would write and
//! that the index lists a candidate for. The job ([`crate::media::dedup::check_held`], a task with Cancel) reads the candidates on a worker; the
//! import on the window's thread then links only what the job proved and writes its own file for everything else.

use super::{Item, MediaData, Source};
use crate::media::dedup::{Sizes, Wanted};
use crate::media::intake::Choice;
use std::path::Path;

/// What the ticked items of the dialog would write: the media files by path and bytes (not a file that is only linked where it is), the files of a
/// "Files" item and of a Word file saved as it is, the mail attachments that are on, and the pictures of a web page. A file or bytes whose size
/// the index lists no candidate for is left out (a cheap look that reads nothing, so a normal import starts no job); empty when the index lists
/// nothing a import may link.
pub fn wanted(items: &[Item], root: &Path) -> Vec<Wanted> {
    let sizes = Sizes::of(root);
    let mut out = Vec::new();
    if sizes.is_empty() {
        return out;
    }
    for it in items.iter().filter(|i| i.include) {
        match &it.source {
            Source::Media { data, how, .. } if *how != Choice::Link => match data {
                MediaData::Path(p) => file(&sizes, p, &mut out),
                #[cfg(any(target_os = "linux", test))]
                MediaData::Bytes(b) => bytes(&sizes, b, &mut out),
            },
            Source::Files(paths) => paths.iter().for_each(|p| file(&sizes, p, &mut out)),
            Source::Docx { path, .. } => file(&sizes, path, &mut out),
            Source::Email { mail, .. } => {
                for (a, on) in mail.attachments.iter().zip(&it.att_on) {
                    if *on {
                        bytes(&sizes, &a.data, &mut out);
                    }
                }
            }
            // the size of a re-encoded picture is not known before it is made: the job makes it
            Source::Clip { clip, .. } => {
                for image in &clip.images {
                    let image = image.clone();
                    out.push(Wanted::Make(Box::new(move || crate::clip::import::reencoded(&image))));
                }
            }
            _ => {}
        }
    }
    out
}

fn file(sizes: &Sizes, path: &Path, out: &mut Vec<Wanted>) {
    if std::fs::metadata(path).is_ok_and(|m| m.is_file() && sizes.lists(m.len())) {
        out.push(Wanted::File(path.to_path_buf()));
    }
}

fn bytes(sizes: &Sizes, data: &[u8], out: &mut Vec<Wanted>) {
    if sizes.lists(data.len() as u64) {
        out.push(Wanted::Bytes(data.to_vec()));
    }
}
