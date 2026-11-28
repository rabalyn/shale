//! Clips that go through the Import dialog, and the first-clip question of a vault (CLIP-009, CLIP-071, CLIP-073).

use super::clip_dialog::DISCARDED;
use super::clip_import_tests::W;
use super::{Modal, ShaleApp};
use crate::clip::receive;
use crate::ui_test_support::poll_until;

impl W {
    /// Frames until `done` holds.
    fn until(&mut self, what: &str, done: impl Fn(&ShaleApp) -> bool) {
        poll_until(what, || {
            self.hl.frame(&mut self.app, vec![]);
            done(&self.app)
        });
    }

    /// The vault's answer to "Show the Import dialog" (CLIP-071), in the window and on disk.
    fn show_dialog(&mut self, answer: Option<bool>) {
        self.app.vdata.settings.clipper.show_import_dialog = answer;
        self.app.save_config();
    }

    fn spooled(&self) -> usize {
        std::fs::read_dir(&self.spool).map_or(0, |d| d.flatten().filter(|e| e.path().is_file()).count())
    }

    /// Press Import in the dialog that is open.
    fn confirm(&mut self) {
        let Some(Modal::Import(mut d)) = self.app.modal.take() else { panic!("no Import dialog") };
        assert!(self.app.import_action(&mut d, crate::import::dialog::ImportAction::Import), "the import is done");
    }

    fn notes_in(&self, folder: &str) -> usize {
        std::fs::read_dir(self.a.join(folder)).map_or(0, |d| d.flatten().count())
    }
}

fn dialog_is_open(app: &ShaleApp) -> bool {
    matches!(app.modal, Some(Modal::Import(_)))
}

// spec: CLIP-073, CLIP-009, CLIP-071
#[test]
fn clip_073_a_clip_for_the_dialog_stays_in_the_spool_until_confirmed_and_lands_where_the_dialog_says() {
    let mut w = W::new("dialog");
    w.show_dialog(Some(true));
    w.clip("A page");
    w.until("the Import dialog", dialog_is_open);
    assert_eq!(w.spooled(), 1, "the clip waits in the spool while the dialog is open");
    {
        let Some(Modal::Import(d)) = &mut w.app.modal else { panic!() };
        assert_eq!(d.items.len(), 1);
        assert!(matches!(d.items[0].source, crate::import::Source::Clip { .. }));
        assert_eq!(d.folder, "webclipper", "the proposed place is the clip target");
        assert!(d.items[0].title.ends_with(" A page"), "{}", d.items[0].title);
        // all editable: the folder, the tags and the file name
        d.folder = "Reading/Web".into();
        d.tags = "later, web".into();
        d.items[0].title = "My name".into();
    }
    w.confirm();
    let text = std::fs::read_to_string(w.a.join("Reading/Web/My name.md")).unwrap();
    assert!(text.contains("title: \"A page\"") && text.contains("later") && text.contains("web"), "{text}");
    assert_eq!(w.spooled(), 0, "deleted after the note is written");
    w.hl.frames(&mut w.app, 2);
    assert!(!dialog_is_open(&w.app) && w.app.clip_import.dialog.asking.is_none());
}

// spec: CLIP-073
#[test]
fn clip_073_cancelling_discards_the_clip_with_a_notice_and_several_clips_are_asked_one_after_the_other() {
    let mut w = W::new("dialog-cancel");
    w.show_dialog(Some(true));
    w.clip("First");
    w.clip("Second");
    w.until("the first dialog", dialog_is_open);
    // never two at once: the second waits while the first is open
    w.hl.frames(&mut w.app, 5);
    assert_eq!((w.spooled(), w.app.clip_import.dialog.queue.len()), (2, 1));
    // (the spool is read in the order of the file names, which are random)
    let first = match &w.app.modal {
        Some(Modal::Import(d)) => match &d.items[0].source {
            crate::import::Source::Clip { clip, .. } => clip.title.clone(),
            other => panic!("{other:?}"),
        },
        _ => panic!("no dialog"),
    };
    // Esc or Cancel: the first is discarded and the notice says so
    w.app.modal = None;
    w.until("the second dialog", |app| dialog_is_open(app) && app.toasts.iter().any(|(t, _)| t == DISCARDED));
    assert_eq!(w.spooled(), 1, "the cancelled clip is gone from the spool, it does not come back");
    {
        let Some(Modal::Import(d)) = &w.app.modal else { panic!() };
        assert!(matches!(&d.items[0].source, crate::import::Source::Clip { clip, .. } if clip.title != first), "the other clip follows");
    }
    w.confirm();
    assert_eq!(w.spooled(), 0);
    assert_eq!(w.notes_in("webclipper"), 1, "only the confirmed one is a note");
}

// spec: CLIP-072, CLIP-073, CLIP-009
#[test]
fn clip_073_the_dialog_action_always_opens_the_dialog_even_when_the_vault_says_save_at_once() {
    let mut w = W::new("dialog-action");
    w.show_dialog(Some(false));
    let text = r#"{"version":1,"action":"dialog","scope":"page","url":"https://e.org/x","title":"Asked","html":"<p>hello</p>"}"#;
    receive(&w.spool, text.as_bytes()).unwrap();
    w.app.clip_import.look_now();
    w.until("the Import dialog", dialog_is_open);
    w.confirm();
    // a clip made with Save to vault is written at once in the same vault
    w.clip("Quick");
    w.until_handled();
    assert_eq!(w.notes_in("webclipper"), 2);
}

// spec: CLIP-071
#[test]
fn clip_071_the_first_clip_of_a_vault_asks_which_default_it_wants_once_and_stores_the_answer_in_the_vault() {
    let mut w = W::new("question");
    w.show_dialog(None);
    w.clip("First");
    w.until("the question", |app| app.clip_import.dialog.question.is_some());
    assert_eq!((w.spooled(), dialog_is_open(&w.app)), (1, false), "the clip waits for the answer");
    assert_eq!(w.app.clip_import.dialog.question.as_ref().unwrap().name, "a", "the question names the vault");
    // the answer: save without the dialog
    w.app.clip_import.dialog.question = None;
    w.show_dialog(Some(false));
    w.app.clip_import.look_now();
    w.until_handled();
    assert_eq!(w.notes_in("webclipper"), 1, "that clip is handled by the answer");
    let stored: serde_json::Value = serde_json::from_slice(&std::fs::read(w.a.join(".shale").join("settings.json")).unwrap()).unwrap();
    assert_eq!(stored["clipper"]["show_import_dialog"], false, "stored in the vault's own settings");
    // the question is not asked again
    w.clip("Second");
    w.until_handled();
    assert!(w.app.clip_import.dialog.question.is_none());
    assert_eq!(w.notes_in("webclipper"), 2);
}

// spec: CLIP-071, CLIP-073
#[test]
fn clip_071_a_clip_for_a_vault_that_is_not_open_waits_and_the_open_vault_button_opens_it_and_then_the_dialog() {
    let mut w = W::new("not-open");
    let b = w.b.clone();
    w.app.cfg.clipper.change(b.clone(), "Web".into());
    w.app.save_config();
    std::fs::write(w.b.join(".shale").join("settings.json"), r#"{"clipper":{"show_import_dialog":true}}"#).unwrap();
    w.clip("Elsewhere");
    w.until("the notice", |app| app.clip_import.dialog.waiting.is_some());
    {
        let waiting = w.app.clip_import.dialog.waiting.as_ref().unwrap();
        assert_eq!((waiting.name.as_str(), waiting.clips), ("b", 1));
    }
    assert_eq!((w.spooled(), dialog_is_open(&w.app), w.app.clip_import.dialog.question.is_none()), (1, false, true));
    // the button switches to that vault, and then the dialog for the clip opens
    // the notice has the button (what it does is `clip_open_waiting_vault`)
    w.hl.frames(&mut w.app, 2);
    assert!(w.hl.text.iter().any(|(t, _)| t == "Open vault"), "{:?}", w.hl.text);
    w.app.clip_open_waiting_vault();
    w.until("the vault b and the dialog", |app| dialog_is_open(app) && app.vault.as_ref().is_some_and(|v| crate::known_vaults::canonical(&v.root) == b));
    assert!(w.app.clip_import.dialog.waiting.is_none(), "the notice is gone");
    w.confirm();
    assert_eq!(std::fs::read_dir(b.join("Web")).unwrap().flatten().count(), 1, "the note is in the vault that was opened");
    assert_eq!(w.spooled(), 0);
}

// spec: CLIP-073
#[test]
fn clip_073_several_clips_are_asked_in_the_order_they_arrived() {
    let mut w = W::new("order");
    w.show_dialog(Some(true));
    // the names of the spool files are random: the file times say which came first
    for (n, title) in ["Third", "First", "Second"].iter().enumerate() {
        w.clip(title);
        let newest = std::fs::read_dir(&w.spool).unwrap().flatten().map(|e| e.path()).find(|p| p.is_file() && std::fs::read_to_string(p).is_ok_and(|t| t.contains(title))).unwrap();
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + [30, 10, 20][n]);
        std::fs::File::options().write(true).open(&newest).unwrap().set_modified(at).unwrap();
    }
    let mut asked = vec![];
    for _ in 0..3 {
        w.until("a dialog", dialog_is_open);
        if let Some(Modal::Import(d)) = &w.app.modal {
            if let crate::import::Source::Clip { clip, .. } = &d.items[0].source {
                asked.push(clip.title.clone());
            }
        }
        w.confirm();
        w.app.clip_import.look_now();
    }
    assert_eq!(asked, ["First", "Second", "Third"]);
}
