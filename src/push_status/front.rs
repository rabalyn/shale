//! The state tint of the open note's front matter (XWIKI-139): the colour of the note's row in the file list, as a background behind its
//! properties, in the editor and in the reading view. The window hands the marks it already has (the same cache the file list draws) to
//! the context once a frame; the editor and the reader look up the open note in it. Nothing is read from disk and nothing is worked out
//! here: a note without a mark, an in-sync note and a dimmed one have no tint.

use super::{look::look, Marks};
use eframe::egui::{Color32, Context, Id};
use std::path::Path;
use std::sync::Arc;

fn slot() -> Id {
    Id::unique("shale-push-marks-for-front-matter")
}

/// Hand `marks` to the editor and the reader for this frame (an empty set takes the previous one away).
pub fn publish(ctx: &Context, marks: &Arc<Marks>) {
    if marks.notes.is_empty() {
        ctx.data_mut(|d| d.remove_temp::<Arc<Marks>>(slot()));
    } else {
        ctx.data_mut(|d| d.insert_temp(slot(), marks.clone()));
    }
}

/// The tint behind the front matter of the note `rel`, from the theme; none for a note that is in sync, has no mark or is dimmed.
pub fn tint(ctx: &Context, rel: &Path) -> Option<Color32> {
    let marks: Arc<Marks> = ctx.data(|d| d.get_temp(slot()))?;
    #[cfg(test)]
    READS.with(|r| r.set(r.get() + 1));
    look(&crate::theme::palette(), marks.notes.get(rel)?.mark).tint
}

#[cfg(test)]
thread_local! {
    /// how many times a tint was looked up in the marks (a test counts them, DEV-130)
    pub(crate) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
