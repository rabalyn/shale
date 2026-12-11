//! The description lines of a sink under its fields on Settings → Publishing (EXT-150, XWIKI-057): a sink whose manifest says `describe = true` is
//! asked `sink/describe` with the settings as typed now and a sample note, and the lines it answers are drawn as hints. A change of what is typed
//! asks again (one request at a time, the newest settings win, `extension/sink/describing.rs`); the request is quiet (no entry in the busy list)
//! and never waits on a timer.

use crate::app::ShaleApp;
use crate::busy::Key;
use crate::extension::sink::describe;
use crate::extension::sink::net;
use crate::extension::sink::state::key_of;
use crate::publish_rules::choice;
use crate::sinks::settings::SinkSettings;
use crate::theme;
use crate::vault::rel_to_string;
use eframe::egui::Ui;
use serde_json::Value;
use shale_source_protocol::{DescribeSample, SinkChoose, SinkDecl};

/// The task of the description of the sink `key`.
const DESCRIBE: Key = Key::new("sink-describe");

/// Whether the plan key `key` is in the folder `home` (the whole vault when `home` is empty).
fn inside(key: &str, home: &str) -> bool {
    home.is_empty() || key.strip_prefix(home).is_some_and(|rest| rest.starts_with('/'))
}

/// The home folder a sink's settings name (`home`, vault-relative with `/`), or empty.
fn home_of(mine: &SinkSettings) -> String {
    mine.values.get("home").and_then(Value::as_str).unwrap_or("").replace('\\', "/").trim().trim_matches('/').to_string()
}

impl ShaleApp {
    /// The first note the publishing rules choose within the sink's home folder: its plan key and title (EXT-150).
    fn describe_sample(&self, decl: &SinkDecl, mine: &SinkSettings) -> Option<DescribeSample> {
        let vault = self.vault.as_ref()?;
        if decl.choose != SinkChoose::PublishRules {
            return None;
        }
        let home = home_of(mine);
        let chosen = choice::choice_by(vault, &self.vdata.settings, &mine.rules, &decl.note_property.clone().unwrap_or_default());
        chosen.chosen.iter().find(|rel| inside(&rel_to_string(rel), &home)).map(|rel| DescribeSample { key: rel_to_string(rel), title: rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() })
    }

    /// The typed settings of a sink as text, for the page to tell a change: the values, and of every secret only whether the keyring holds one.
    fn describe_typed(&mut self, addon: &str, decl: &SinkDecl, mine: &SinkSettings, sample: &Option<DescribeSample>) -> String {
        let stored: Vec<bool> = decl
            .secret_fields()
            .iter()
            .map(|field| *self.addons_app.sinks.stored.entry(format!("{}/{field}", key_of(addon, &decl.id))).or_insert_with(|| net::is_stored(addon, decl, field)))
            .collect();
        serde_json::json!([mine.values, stored, sample]).to_string()
    }

    /// The description lines of sink `decl` under its fields: asks the helper when the typed settings changed and draws what it answered. A sink that
    /// does not describe, a helper that is off or failed, and an answer with no line show nothing.
    pub(crate) fn sink_describe_ui(&mut self, ui: &mut Ui, addon: &str, decl: &SinkDecl, mine: &SinkSettings) {
        if !decl.describe {
            return;
        }
        let key = key_of(addon, &decl.id);
        let sample = self.describe_sample(decl, mine);
        let typed = self.describe_typed(addon, decl, mine, &sample);
        let describing = self.addons_app.sinks.describing.entry(key.clone()).or_default();
        describing.see(&typed);
        describing.poll();
        if let Some(seq) = describing.due() {
            if !self.start_sink_describe(addon, decl, mine, sample, seq) {
                self.addons_app.sinks.describing.entry(key.clone()).or_default().give_up(seq);
            }
        }
        for line in &self.addons_app.sinks.describing.entry(key).or_default().lines {
            theme::hint(ui, line.clone());
        }
    }

    /// Starts the request for sequence number `seq` as a quiet background job; false when the helper cannot be started.
    fn start_sink_describe(&mut self, addon: &str, decl: &SinkDecl, mine: &SinkSettings, sample: Option<DescribeSample>, seq: u64) -> bool {
        let Ok((decl, helper, caps)) = self.addons_app.sink_target(addon, &decl.id) else { return false };
        let Ok(launcher) = self.addons_app.sink_launcher(addon, helper, caps, Vec::new(), Vec::new()) else { return false };
        let (addon_id, ctx, values) = (addon.to_string(), self.ctx.clone(), mine.values.clone());
        let root = self.vault.as_ref().map(|v| v.root.clone()).unwrap_or_default();
        let key = key_of(addon, &decl.id);
        let job = self.busy.spawn_cancellable_quiet(
            DESCRIBE.with(&key),
            format!("Describing {}…", decl.name),
            move |cancel| describe::describe(launcher, &addon_id, &decl, &values, &root, sample, cancel),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        match job {
            Some(job) => {
                self.addons_app.sinks.describing.entry(key).or_default().begin(seq, job);
                true
            }
            None => false,
        }
    }
}
