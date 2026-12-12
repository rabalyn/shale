//! Select all the text of a one-line field (EDIT-242): the palette's text step, the search box
//! and a lane rename put the old text under the selection so that typing replaces it. The state of
//! the text box is set here, in one place, and only for a field that is not the note editor.

use eframe::egui;

/// Select chars `0..chars` of the text box with the id `id` (the keyboard then replaces them).
pub(crate) fn select_all(ctx: &egui::Context, id: egui::Id, chars: usize) {
    let mut st = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(chars))));
    st.store(ctx, id);
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EDIT-242
    #[test]
    fn edit_242_select_all_stores_the_range_of_the_whole_text() {
        let ctx = egui::Context::default();
        let id = egui::Id::unique("field-select-test");
        select_all(&ctx, id, 7);
        let range = egui::text_edit::TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range()).expect("a range is stored");
        assert_eq!((range.secondary.index.0, range.primary.index.0), (0, 7));
        select_all(&ctx, id, 0);
        let range = egui::text_edit::TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range()).expect("a range is stored");
        assert_eq!((range.secondary.index.0, range.primary.index.0), (0, 0));
    }
}
