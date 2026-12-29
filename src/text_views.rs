//! Every view and panel, and how its text is selected (TXT-006). The window asks this list when it draws one, so a new
//! view or panel does not build until it says so; a test asks the same for the sources.

use crate::app::{RightPanel, View};

/// How the text of a view or panel is selected and copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Text {
    /// What is shown: texts are selected by dragging, the right-click menu has Copy, Copy line (the row under the
    /// pointer) and Select all (the shown rows, as lines). An item drawn in it (a note, a message, a forge item)
    /// has a menu of its own.
    Shown,
    /// Not through this: the reason.
    Not(&'static str),
}

pub(crate) fn of_view(view: &View) -> Text {
    match view {
        View::Empty | View::Base(_) | View::Text(_) | View::Tasks | View::Boards | View::Keymap | View::Unlinked | View::Trash | View::ReleaseNotes | View::Source(_) => Text::Shown,
        View::Note(_) => Text::Not("the reading view selects the whole note itself; the editor has its own selection and menu"),
        View::Drawing(_) => Text::Not("a drawing: a drag moves its elements"),
        View::Graph(_) => Text::Not("a graph: a drawing whose drag moves it"),
        View::Diagram(_) => Text::Not("a diagram: a drag moves the page"),
        View::SettingsFile => Text::Not("an editor, with its own selection"),
    }
}

pub(crate) fn of_panel(panel: RightPanel) -> Text {
    match panel {
        RightPanel::Backlinks | RightPanel::Outgoing | RightPanel::Outline | RightPanel::Source(_) | RightPanel::History | RightPanel::Thread | RightPanel::FocusTimer => Text::Shown,
        RightPanel::LocalGraph => Text::Not("a graph: a drawing whose drag moves it"),
    }
}

/// The built-in sources, whose main views, panels and sidebar panes are all [`Text::Shown`]; a view of an add-on
/// is shown the same way.
#[cfg(test)]
const SOURCES: [&str; 5] = ["calendar", "mail", "social", "chat", "forge"];

#[cfg(test)]
mod tests {
    use super::*;

    // spec: TXT-006
    #[test]
    fn txt_006_every_source_of_a_view_panel_or_pane_says_how_its_text_is_selected() {
        let listed = |key: &crate::registry::Key| key.is_core() && SOURCES.contains(&key.name());
        for (key, _) in crate::view_sources::builtin::registry().iter() {
            assert!(listed(key), "the view {key} is not in text_views::SOURCES");
        }
        for (key, _) in crate::panel_sources::builtin().iter() {
            assert!(listed(key), "the panel {key} is not in text_views::SOURCES");
        }
        for (key, _) in crate::sidebar_sources::sources().iter() {
            assert!(listed(key), "the sidebar source {key} is not in text_views::SOURCES");
        }
    }
}
