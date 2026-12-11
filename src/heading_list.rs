//! Go to a heading of the open note (`global.go_to_heading`, Ctrl+Shift+O, KEY-074): a list window (NAV-049) with the
//! headings of the open note, fuzzy-matched on what is typed. Enter jumps to the chosen one and closes the window, Esc
//! closes it.

use crate::app::muted;
use crate::dialog::Dialog;
use crate::keys::Keymap;
use crate::picker::ListKeys;
use eframe::egui::{self, Context, FontId};

/// A heading of the note: its line (from 0), its level and its title.
#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub line: usize,
    pub level: usize,
    pub title: String,
}

/// The headings of `text` that `query` matches, in the order of the note (every heading when nothing is typed).
pub fn list(text: &str, query: &str) -> Vec<Entry> {
    crate::markdown::find_headings(text).into_iter().filter(|(_, _, title)| crate::markdown::fuzzy_score(query.trim(), &crate::markdown::heading_plain(title)).is_some()).map(|(line, level, title)| Entry { line, level, title }).collect()
}

/// What a frame of the window decided.
pub struct Outcome {
    /// the window stays open
    pub keep: bool,
    /// the line of the heading chosen
    pub jump: Option<usize>,
}

/// Draw the window over `query` and the selected row `sel`, for the headings of `text`.
pub fn show(ctx: &Context, text: &str, query: &mut String, sel: &mut usize, keymap: &Keymap) -> Outcome {
    let mut out = Outcome { keep: true, jump: None };
    let resp = Dialog::new("go-to-heading", "Go to a heading").width(520.0).show(ctx, |ui| {
        let r = ui.add(egui::TextEdit::singleline(query).hint_text("Heading…").desired_width(f32::INFINITY).font(FontId::proportional(16.0)));
        r.request_focus();
        let items = list(text, query);
        let keys = ListKeys::take(ui, keymap);
        keys.select(sel, items.len());
        let mut pick = (keys.enter && !items.is_empty()).then_some(*sel);
        for (i, e) in items.iter().enumerate() {
            let indent = "    ".repeat(e.level.saturating_sub(1));
            if ui.selectable_label(i == *sel, format!("{indent}{}", crate::markdown::heading_plain(&e.title))).clicked() {
                pick = Some(i);
            }
        }
        if items.is_empty() {
            ui.label(muted("No heading"));
        }
        crate::theme::prose(ui, muted(ListKeys::hint(keymap)).size(11.5));
        if let Some(p) = pick {
            out.jump = Some(items[p].line);
            out.keep = false;
        }
        if keys.esc {
            out.keep = false;
        }
    });
    out.keep &= !resp.should_close();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: KEY-074
    #[test]
    fn key_074_the_list_has_the_headings_in_order_and_what_is_typed_narrows_it() {
        let text = "intro\n# One\nbody\n## Two and a half\n```\n# not a heading\n```\n### Three\n";
        let all = list(text, "");
        assert_eq!(all.iter().map(|e| (e.line, e.level, e.title.as_str())).collect::<Vec<_>>(), [(1, 1, "One"), (3, 2, "Two and a half"), (7, 3, "Three")]);
        assert_eq!(list(text, "thr").iter().map(|e| e.line).collect::<Vec<_>>(), [7]);
        assert!(list(text, "zzz").is_empty());
        assert!(list("no headings here\n", "").is_empty());
    }
}
