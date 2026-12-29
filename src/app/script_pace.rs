//! What the `--keys` script of a run does besides acting on the window: typing and gliding between steps
//! (DEV-140 to DEV-143), files dropped (BUILD-007) and the debug lines of a step. Parts of `feed_script`.

use super::ShaleApp;
use crate::script::{pace, Step};
use eframe::egui;

impl ShaleApp {
    /// The frames between two steps belong to what the last step started: the characters of a `type:` step and the
    /// places of a pointer gliding to its target (DEV-141, DEV-143). `true`: this frame is theirs, no step is taken.
    pub(super) fn feed_pace(&mut self, raw: &mut egui::RawInput) -> bool {
        if !self.script.pace.busy() {
            return false;
        }
        // (the picture and the end of a recording wait for it)
        self.script.last_frame = self.frames;
        self.script.pace.tick(self.frames, &mut raw.events);
        true
    }

    /// A pointer step is taken while the pointer is drawn: it glides to its target first (DEV-143). The step is put
    /// back to act when the glide is done; `true`: the step has not acted.
    pub(super) fn glide_start(&mut self, step: &Step, raw: &mut egui::RawInput) -> bool {
        let Some(target) = pace::pointer_target(step).filter(|_| self.script.pace.pointer) else { return false };
        let to = self.script.point(target);
        if !self.script.pace.glide_to(to) {
            return false;
        }
        self.script.push_front(step.clone());
        self.script.last_frame = self.frames;
        self.script.pace.tick(self.frames, &mut raw.events);
        true
    }

    /// The steps that change something outside the window: the settings file (DEV-102), a second `shale mcp` (DEV-104) and a
    /// request to the test runner (DEV-105). `Err`: the message that fails the run.
    pub(super) fn feed_live(&mut self, step: &Step) -> Result<(), String> {
        match step {
            Step::WriteConfig(text) if self.config_kept => crate::script_live::write_config(text),
            Step::WriteConfig(_) => Err("write-config needs a run that keeps its settings file (SHALE_KEEP_CONFIG=1)".into()),
            // the wait for the answer is a check that takes the front of the script (DEV-105)
            Step::Server(name) => self.script.server.request(name).map(|done| self.script.push_front(Step::ServerWait(done, name.clone()))),
            Step::SpawnMcp(request) if self.handover.is_some() => self.script.children.spawn_mcp(request),
            Step::SpawnMcp(_) => Err("spawn-mcp needs a run that listens for a second process (SHALE_SCRIPT_INSTANCE=1)".into()),
            _ => Ok(()),
        }
    }

    /// The files of a `drop:` step and the data of a `dropdata:` step (BUILD-007).
    pub(super) fn feed_drop(&mut self, raw: &mut egui::RawInput, step: &Step) {
        match step {
            Step::Drop(at, paths) => match at {
                // files dropped at a place by another program: a file list at the pointer, the
                // way `wl_drop` delivers it (IMP-002, BUILD-007)
                #[cfg(target_os = "linux")]
                Some(t) => {
                    let pos = self.script.point(t);
                    raw.events.push(egui::Event::PointerMoved(pos));
                    let list: String = paths.iter().map(|p| format!("{}\r\n", crate::import::file_uri(p))).collect();
                    self.drag.fake_drops.push(crate::import::wl_drop::DropEvent::Drop { x: pos.x, y: pos.y, parts: vec![("text/uri-list".into(), list.into_bytes())], offered: vec!["text/uri-list".into()], report: vec![] });
                }
                _ => paths.iter().for_each(|p| raw.dropped_files.push(std::sync::Arc::new(super::ScriptDrop(p.clone())))),
            },
            Step::DropData(rest) => {
                // data dropped by another program at the pointer: dropdata:text/plain:hello
                // (several kinds: dropdata:text/uri-list:|text/x-moz-url:link — an empty part is allowed)
                #[cfg(target_os = "linux")]
                if let Some((mime, data)) = rest.split_once(':') {
                    let at = self.ctx.as_ref().and_then(|c| c.input(|i| i.pointer.latest_pos())).unwrap_or_default();
                    let data = if let Some(f) = data.strip_prefix('@') { crate::fsutil::read(f).unwrap_or_default() } else { data.replace("\\n", "\n").into_bytes() };
                    let mut parts = vec![(mime.to_string(), data)];
                    // more kinds follow as ";;kind:data"
                    if let Some(pos) = parts[0].1.windows(2).position(|w| w == b";;") {
                        let rest = String::from_utf8_lossy(&parts[0].1[pos + 2..]).into_owned();
                        parts[0].1.truncate(pos);
                        for p in rest.split(";;") {
                            if let Some((m, d)) = p.split_once(':') {
                                parts.push((m.to_string(), d.as_bytes().to_vec()));
                            }
                        }
                    }
                    let offered = parts.iter().map(|p| p.0.clone()).collect();
                    self.drag.fake_drops.push(crate::import::wl_drop::DropEvent::Drop { x: at.x, y: at.y, parts, offered, report: vec![] });
                }
                #[cfg(not(target_os = "linux"))]
                let _ = rest;
            }
            _ => {}
        }
    }

    /// With `SHALE_DEBUG`: the step as it was taken, and the state of the editor and the drawing after it.
    pub(super) fn debug_step(&self, step: &str) {
        if std::env::var_os("SHALE_DEBUG").is_some() {
            if let Some(d) = self.current_path().and_then(|p| self.drawings.get(&p)) {
                eprintln!("step {step:?}: drawing {}", d.debug_state());
            }
            if let (Some(t), Some(p)) = (self.tabbar.tabs.get(self.tabbar.active), self.current_path()) {
                let tail: String = self.notes.get(&p).map(|d| d.text.chars().rev().take(40).collect::<Vec<_>>().into_iter().rev().collect()).unwrap_or_default();
                eprintln!("step {step:?}: tabs={} active={} tab_id={} editor={:?} picker_visible={} {} tail={tail:?}", self.tabbar.tabs.len(), self.tabbar.active, t.id, t.editor.id, t.editor.picker_visible(), t.editor.debug_state());
            }
        }
    }
}
