//! The quick switcher (NAV-005, Ctrl+P): a text field over the notes of the vault, found by file name, path, title line
//! and `title:` property (VAULT-052), and a row to create the note typed. The list is made once for a typed text and a
//! state of the names of the vault, not for every frame (PERF-041, #1104).

use crate::app::{muted, Action};
use crate::dialog::Dialog;
use crate::keys::Keymap;
use crate::name_match::{self, Names, Needle};
use crate::picker::ListKeys;
use crate::theme;
use crate::vault::{name_key, rel_to_string, Vault};
use eframe::egui::{self, Context, FontId};
use std::path::{Path, PathBuf};

/// How many notes the list shows at most.
const MAX_ROWS: usize = 12;

/// The list made for a typed text: the notes, best first, and whether a row creates the note typed.
#[derive(Debug, PartialEq, Eq)]
pub struct Listed {
    /// (the file, the name shown)
    pub items: Vec<(PathBuf, String)>,
    pub create: bool,
}

/// The list for `query` over `names`: files fuzzy-matched on their path, then the notes found by a title as
/// `Title → name`; best score first, then by name; the first twelve.
pub fn list(names: &Names, query: &str) -> Listed {
    let needle = Needle::new(query);
    let mut items: Vec<(i32, &Path, String)> = names.files.iter().filter_map(|f| needle.score(&f.path_key).map(|s| (s, f.rel.as_path(), f.shown.clone()))).collect();
    for t in &names.titles {
        if let (Some(s), Some(f)) = (needle.score(&t.key), t.file.and_then(|i| names.files.get(i))) {
            items.push((s, t.rel.as_path(), format!("{} → {}", t.text, f.shown)));
        }
    }
    items.sort_by(|a, b| b.0.cmp(&a.0).then(a.2.cmp(&b.2)));
    items.truncate(MAX_ROWS);
    let typed = name_key(query.trim());
    let create = !query.trim().is_empty() && !items.iter().any(|(_, _, n)| name_key(n) == typed) && !names.has_title(&typed);
    Listed { items: items.into_iter().map(|(_, rel, name)| (rel.to_path_buf(), name)).collect(), create }
}

/// What the switcher keeps between frames: the names of the vault, and the list made for a typed text.
#[derive(Default)]
pub struct State {
    names: name_match::Cache,
    made: Option<((u64, u64), String, Listed)>,
}

impl State {
    /// The list for `query`, made again only when the text or the names of the vault differ from the last call.
    fn listed(&mut self, vault: &Vault, query: &str) -> &Listed {
        let stamp = name_match::stamp(vault);
        if !self.made.as_ref().is_some_and(|(s, q, _)| *s == stamp && q == query) {
            let made = list(self.names.get(vault), query);
            self.made = Some((stamp, query.to_string(), made));
        }
        &self.made.as_ref().expect("made above").2
    }
}

/// Draw the switcher over `query` and the selected row `sel`; a pick is pushed to `actions`. False when it is done.
pub fn show(ctx: &Context, query: &mut String, sel: &mut usize, state: &mut State, vault: Option<&Vault>, keymap: &Keymap, actions: &mut Vec<Action>) -> bool {
    let mut keep = true;
    let resp = Dialog::new("quick-switch", "Open a note").width(520.0).show(ctx, |ui| {
        let r = ui.add(egui::TextEdit::singleline(query).hint_text("Find or create a note…").desired_width(f32::INFINITY).font(FontId::proportional(16.0)));
        r.request_focus();
        let Some(v) = vault else { return };
        let Listed { items, create } = state.listed(v, query);
        let n = items.len() + *create as usize;
        let keys = ListKeys::take(ui, keymap);
        keys.select(sel, n);
        let mut pick: Option<usize> = if keys.enter && n > 0 { Some(*sel) } else { None };
        for (i, (rel, name)) in items.iter().enumerate() {
            let folder = rel.parent().map(rel_to_string).unwrap_or_default();
            let label = if folder.is_empty() { name.clone() } else { format!("{name}    {folder}") };
            if ui.selectable_label(i == *sel, label).clicked() {
                pick = Some(i);
            }
        }
        if *create && ui.selectable_label(*sel == items.len(), egui::RichText::new(format!("＋ Create “{}”", query.trim())).color(theme::palette().link_missing)).clicked() {
            pick = Some(items.len());
        }
        theme::prose(ui, muted(ListKeys::hint(keymap)).size(11.5));
        if let Some(p) = pick {
            if p < items.len() {
                actions.push(Action::Open { rel: items[p].0.clone(), new_tab: false });
            } else {
                actions.push(Action::OpenLink { target: query.trim().to_string(), heading: None, at: None, from: None, new_tab: false });
            }
            keep = false;
        }
        if keys.esc {
            keep = false;
        }
    });
    keep && !resp.should_close()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::name_match::{built, scored};

    /// A vault with umlauts, a decomposed name, titles (date prefix and property), aliases, equal names in two folders
    /// and a file that is no note.
    fn vault(tag: &str) -> (Vault, test_dir::TestDir) {
        let d = test_dir::TestDir::new(tag);
        let files: &[(&str, &str)] = &[
            ("Übersicht.md", "x\n"),
            ("Cafe\u{301} Plan.md", "x\n"),
            ("261117_Roadmap.md", "x\n"),
            ("Plan.md", "---\naliases: [Fahrplan]\n---\nx\n"),
            ("A/Plan.md", "x\n"),
            ("B/Plan.md", "---\ntitle: Printer is on fire\n---\nx\n"),
            ("TICKET-4711.md", "---\ntitle: Brennender Drucker\naliases: [Burning]\n---\nx\n"),
            ("Notes/Straße.md", "x\n"),
            ("pic.png", ""),
            ("Sketch.excalidraw.md", "x\n"),
        ];
        for (p, t) in files {
            let abs = d.join(p);
            std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
            std::fs::write(abs, t).unwrap();
        }
        (Vault::open(&d).unwrap(), d)
    }

    /// The list as it was made before the names were kept (every frame, from the vault).
    fn old_way(v: &Vault, query: &str) -> Listed {
        let mut items: Vec<(i32, PathBuf, String)> = v.files.iter().filter_map(|f| crate::markdown::fuzzy_score(query, &rel_to_string(&f.rel)).map(|s| (s, f.rel.clone(), f.display_name()))).collect();
        for (title, rel) in v.all_titles() {
            if let (Some(s), Some(f)) = (crate::markdown::fuzzy_score(query, &title), v.file(rel)) {
                items.push((s, rel.to_path_buf(), format!("{title} → {}", f.display_name())));
            }
        }
        items.sort_by(|a, b| b.0.cmp(&a.0).then(a.2.cmp(&b.2)));
        items.truncate(12);
        let create = !query.trim().is_empty() && !items.iter().any(|(_, _, n)| name_key(n) == name_key(query.trim())) && !v.all_titles().iter().any(|(t, _)| name_key(t) == name_key(query.trim()));
        Listed { items: items.into_iter().map(|(_, rel, name)| (rel, name)).collect(), create }
    }

    const QUERIES: &[&str] = &[
        "",
        "a",
        "p",
        "ü",
        "Übers",
        "uebersicht",
        "cafe",
        "Caf\u{e9}",
        "Cafe\u{301}",
        "PLAN",
        "plan",
        "  plan ",
        "fahrplan",
        "printer",
        "Printer is on fire",
        "brenn",
        "burning",
        "strasse",
        "straße",
        "roadmap",
        "A/Pl",
        "png",
        "sketch",
        "zz-new",
        "pl an",
        "tkt",
    ];

    // spec: PERF-041
    #[test]
    fn perf_041_the_list_is_the_one_the_old_way_made_for_every_query() {
        let (v, _d) = vault("sw-same");
        let mut names = name_match::Cache::default();
        for q in QUERIES {
            assert_eq!(list(names.get(&v), q), old_way(&v, q), "query {q:?}");
        }
        assert!(old_way(&v, "Printer is on fire").items.iter().any(|(_, n)| n.starts_with("Printer is on fire → ")), "the titles are found");
        assert!(old_way(&v, "zz-new").create && !old_way(&v, "Plan").create, "the row that creates the note");
    }

    // spec: PERF-041
    #[test]
    fn perf_041_an_unchanged_frame_scores_no_name_and_a_typed_character_scores_each_name_once() {
        let (v, _d) = vault("sw-count");
        let mut state = State::default();
        let (b0, s0) = (built(), scored());
        state.listed(&v, "");
        let per_name = v.files.len() + v.all_titles().len();
        assert_eq!((built() - b0, scored() - s0), (1, per_name), "the first frame collects the names once and scores each once");
        for _ in 0..5 {
            state.listed(&v, "");
        }
        assert_eq!((built() - b0, scored() - s0), (1, per_name), "five more frames with the box unchanged: no name scored");
        let s1 = scored();
        state.listed(&v, "pl");
        assert_eq!((built() - b0, scored() - s1), (1, per_name), "a typed character scores each name once and collects no names");
        state.listed(&v, "pl");
        assert_eq!(scored() - s1, per_name, "the frames after it score nothing");
    }

    // spec: PERF-041
    #[test]
    fn perf_041_a_note_made_renamed_deleted_or_retitled_shows_up_while_the_list_is_open() {
        let (mut v, _d) = vault("sw-change");
        let mut state = State::default();
        let shown = |state: &mut State, v: &Vault, q: &str| state.listed(v, q).items.iter().map(|(_, n)| n.clone()).collect::<Vec<_>>();
        assert!(shown(&mut state, &v, "zebra").is_empty());
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("Zebra crossing.md"), "x\n").unwrap();
        assert_eq!(shown(&mut state, &v, "zebra"), ["Zebra crossing"], "a note made");
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("Zebra crossing.md"), Path::new("Okapi.md"), false).unwrap();
        assert!(shown(&mut state, &v, "zebra").is_empty() && shown(&mut state, &v, "okapi") == ["Okapi"], "a note renamed");
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("Okapi.md")).unwrap();
        assert!(shown(&mut state, &v, "okapi").is_empty(), "a note deleted");
        v.set_note_text(Path::new("Plan.md"), "---\ntitle: Quokka\n---\nx\n");
        assert_eq!(shown(&mut state, &v, "quokka"), ["Quokka → Plan"], "a title property changed");
        v.set_note_text(Path::new("Plan.md"), "---\ntitle: Wombat\n---\nx\n");
        assert!(shown(&mut state, &v, "quokka").is_empty() && shown(&mut state, &v, "wombat") == ["Wombat → Plan"]);
        // a key typed into plain prose changes no name: the names are kept, the list is what it was
        let b = built();
        v.set_note_text(Path::new("Plan.md"), "---\ntitle: Wombat\n---\nxy\n");
        assert_eq!(shown(&mut state, &v, "wombat"), ["Wombat → Plan"]);
        assert_eq!(built(), b, "no names collected again for a plain key");
    }
}
