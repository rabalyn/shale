//! `--replay` in the window (DEV-147): the input of an event log goes into the frames of the run, as the script's steps do.
//! The reader and the queue are [`crate::events::replay`]; this is only the feeding.

use super::ShaleApp;
use crate::events::replay::Replay;
use eframe::egui;

impl ShaleApp {
    /// `--replay`: the input the run replays (DEV-147).
    pub fn set_replay(&mut self, replay: Replay) {
        self.script.replay = replay;
    }

    /// Add the input of the log that belongs to this frame to the window's input. It starts, like a script, at frame 30 and
    /// when the vault is read; `last_frame` is moved with it, so the picture and the end of a recording wait a beat after the last input.
    pub(super) fn feed_replay(&mut self, raw: &mut egui::RawInput) {
        if self.script.replay.is_done() || self.frames < 30 || self.vault_load.is_loading() {
            return;
        }
        let events = self.script.replay.due(self.frames);
        if !events.is_empty() {
            self.script.last_frame = self.frames;
            raw.events.extend(events);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Modal, Options};
    use crate::events::replay::parse;
    use crate::ui_test_support::Headless;

    const HEADER: &str = r#"{"format":"shale-events","version":1,"build":"t","meta":{},"clock":"fake","content":false}"#;

    struct W {
        app: ShaleApp,
        hl: Headless,
        _base: test_dir::TestDir,
    }

    impl W {
        fn new(tag: &str, lines: &[&str]) -> W {
            let base = test_dir::TestDir::new(&format!("replay-feed-{tag}"));
            let dir = base.join("vault");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("Welcome.md"), "# Welcome\n\nHello\n").unwrap();
            let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir), view: None, keys: None }, false);
            app.keymap = crate::keys::Keymap::from_overrides_for(&app.cfg.keybindings, false);
            app.open(std::path::Path::new("Welcome.md"), false);
            let mut w = W { app, hl: Headless::new(), _base: base };
            w.hl.frames(&mut w.app, 6);
            w.hl.settle(&mut w.app);
            let text = format!("{HEADER}\n{}\n", lines.join("\n"));
            w.app.set_replay(parse(&text, "t.jsonl", false).unwrap());
            w
        }

        /// The window frames `from..to`, as a run counts them: each one is given the input of the replay.
        fn run(&mut self, from: u32, to: u32) -> Vec<(u32, usize)> {
            (from..to)
                .map(|f| {
                    let mut given = 0;
                    self.app.frames = f;
                    self.hl.frame_with(&mut self.app, vec![], |app, raw| {
                        app.feed_replay(raw);
                        given = raw.events.len();
                    });
                    (f, given)
                })
                .collect()
        }
    }

    const CTRL_N: [&str; 2] = [r#"{"f":10,"kind":"input","what":"key","key":"N","mods":"ctrl","pressed":true,"repeat":false}"#, r#"{"f":10,"kind":"input","what":"key","key":"N","mods":"ctrl","pressed":false,"repeat":false}"#];

    // spec: DEV-147
    #[test]
    fn dev_147_a_replayed_key_reaches_the_window_and_acts_in_the_frame_of_the_log() {
        let mut lines = vec![r#"{"f":10,"kind":"ui","what":"modal","id":"settings","open":true}"#];
        lines.extend(CTRL_N);
        let mut w = W::new("key", &lines);
        // nothing before frame 30: the first input is the first frame of the replay
        let given = w.run(0, 29);
        assert!(given.iter().all(|(_, n)| *n == 0) && !w.app.script.replay.is_done() && !w.app.script.finished());
        let given = w.run(29, 40);
        assert_eq!(given.iter().filter(|(_, n)| *n > 0).collect::<Vec<_>>(), [&(30, 2)], "both events of the log's frame come in frame 30");
        w.hl.frames(&mut w.app, 3);
        assert!(matches!(w.app.modal, Some(Modal::Palette)), "Ctrl+N opens the palette box, and the `ui` line of the log did nothing");
        assert!(w.app.script.replay.is_done() && w.app.script.finished());
        assert_eq!(w.app.script.last_frame, 30, "the picture waits a beat after the last input");
    }

    // spec: DEV-147
    #[test]
    fn dev_147_input_is_spread_over_the_frames_of_the_log() {
        let mut w = W::new("spread", &[r#"{"f":3,"kind":"input","what":"move","x":5,"y":5}"#, r#"{"f":8,"kind":"input","what":"move","x":6,"y":6}"#, r#"{"f":20,"kind":"input","what":"move","x":7,"y":7}"#]);
        let frames: Vec<u32> = w.run(30, 70).into_iter().filter(|(_, n)| *n > 0).map(|(f, _)| f).collect();
        assert_eq!(frames, [30, 35, 47]);
        assert_eq!(w.app.script.last_frame, 47);
    }
}
