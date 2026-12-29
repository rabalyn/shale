//! The engine of an add-on on its page in Settings (EXT-221, EXT-232): the section shows the engine's version and the fonts it brings, as `engine/check` answers, and for an
//! add-on whose helper does not fit this Shale (it lacks the protocol feature `engines`) that the engine is disabled, with the reason of EXT-030. The question is asked once in the
//! background when the page is first drawn, and again on the button; it is quiet (no entry in the busy list until it takes long).

use super::ShaleApp;
use crate::busy::Key;
use crate::extension::engine::call::check_job;
use crate::extension::engine::catalog::Engine;
use crate::extension::engine::state::Check;
use crate::i18n::tr_args;
use crate::theme;
use eframe::egui::Ui;
use shale_source_protocol::EngineAccepts;

/// The task of the check of the engine `key`.
const CHECK: Key = Key::new("engine-check");

impl ShaleApp {
    /// The section of `engine` on the page of its add-on. An engine of an add-on that is switched off is not asked (the page says that the add-on is off).
    pub(crate) fn engine_ui(&mut self, ui: &mut Ui, engine: &Engine) {
        theme::section(ui, engine.decl.name.clone());
        if !engine.on {
            return;
        }
        let key = engine.key();
        if self.addons_app.engine_checks.poll(&key).is_none() {
            self.start_engine_check(&key);
        }
        let name = engine.decl.name.as_str();
        match self.addons_app.engine_checks.poll(&key) {
            Some(Check::Running(_)) | None => {
                theme::hint(ui, tr_args("addon-page-engine-checking", &[("name", name)]));
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            }
            Some(Check::Done(Ok(checked))) => {
                theme::hint(ui, tr_args("addon-page-engine-line", &[("name", name), ("version", checked.version.as_str()), ("fonts", checked.fonts.join(", ").as_str())]));
            }
            Some(Check::Done(Err(why))) => {
                theme::problem(ui, tr_args("addon-page-engine-disabled", &[("name", name), ("reason", why.as_str())]));
            }
        }
        if crate::clickable::pointer(ui.button(tr_args("addon-page-engine-check", &[("name", name)]))).clicked() {
            self.addons_app.engine_checks.forget(&key);
        }
    }

    /// Starts the check of the engine `key` as a quiet background job; when the helper cannot be started the answer is the reason.
    fn start_engine_check(&mut self, key: &str) {
        // an engine that accepts `latex` is asked about the TeX the person chose (Settings → Add-ons → LaTeX): its programs' folder goes into the question (EXT-268)
        let latex = self.addons_app.engines(&self.cfg.enabled_addons).iter().any(|e| e.key() == key && e.decl.accepts == EngineAccepts::Latex);
        let tex = match (latex, self.tex.detection.as_ref().map(|d| d.selected(self.cfg.tex.engine))) {
            (false, _) => None,
            (true, Some(Ok(engine))) => Some(engine.clone()),
            (true, Some(Err(why))) => return self.addons_app.engine_checks.failed(key, format!("No TeX can be used: {why}")),
            (true, None) => return self.addons_app.engine_checks.failed(key, "Shale is still looking for a TeX: press Check again in a moment.".to_string()),
        };
        let job = match check_job(&self.addons_app, &self.cfg.enabled_addons, key, tex.as_ref()) {
            Ok(job) => job,
            Err(e) => return self.addons_app.engine_checks.failed(key, e.to_string()),
        };
        let ctx = self.ctx.clone();
        let started = self.busy.spawn_cancellable_quiet(
            CHECK.with(key),
            "Checking the engine…",
            move |cancel| job.run(cancel),
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        match started {
            Some(job) => self.addons_app.engine_checks.running(key, job),
            None => self.addons_app.engine_checks.failed(key, "another check of this engine runs".to_string()),
        }
    }
}
