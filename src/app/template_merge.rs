//! Inserting a template with its front matter (TPL-076 to TPL-080, #1211): the body goes at the cursor, the front matter is merged into
//! the note, and every key whose value differs is asked as a step of the palette's box. The merge itself is `templates::merge`, a pure
//! function; this is the window's part: the keys no template may change, the steps, and the one undo step.
//!
//! [`ShaleApp::ask_differing_keys`] is the reusable entry point: a header, the questions (key, old, new, is it a list) and what to do with the
//! decisions. "Update from event" (TPL-086, #1215) asks its keys through it.

use super::ShaleApp;
use crate::i18n::{tr, tr_args};
use crate::palette::{self, Answer, Step};
use crate::templates::merge::{self, Choice, Decision, Owned, Plan, Question};
use crate::templates::{Expanded, InsertAt};

use std::sync::{Arc, Mutex};

/// The source of the palette flow that asks the keys; like the template's questions it is no line of the list.
pub(super) const SOURCE: &str = "template-merge";
const ASK: &str = "ask";

/// The keys that Shale itself writes into the notes it makes of mail and events: ids of the other side, never the person's to change.
const HOST_KEYS: [&str; 8] = ["message-id", "in-reply-to", "references", "thread-id", "event-uid", "event-stamp", "event-data", "event-reply-stamp"];

/// What is done with the decisions of the questions.
pub(crate) type MergeDone = Box<dyn FnOnce(&mut ShaleApp, Vec<Decision>) + Send>;

/// The questions being asked, and the answers so far.
struct Asking {
    title: String,
    questions: Vec<Question>,
    summary: String,
    answers: Vec<Choice>,
    done: Option<MergeDone>,
}

/// The choices of the question of a key as the box lists them, in the order of `merge::choices` (TPL-078); "Update from event" asks the same ones.
pub(super) fn merge_choice_options(q: &Question) -> Vec<String> {
    merge::choices(q.is_list)
        .into_iter()
        .map(|c| match c {
            Choice::Keep => tr_args("tpl-merge-keep", &[("old", q.old.as_str())]),
            Choice::Overwrite => tr_args("tpl-merge-overwrite", &[("new", q.new.as_str())]),
            Choice::Add => tr_args("tpl-merge-add", &[("new", q.new.as_str())]),
            Choice::KeepRest => tr("tpl-merge-keep-rest"),
            Choice::OverwriteRest => tr("tpl-merge-overwrite-rest"),
        })
        .collect()
}

impl Asking {
    /// The step of the question to ask now: the header says which one it is, the field what is asked, the choices are listed in order (TPL-078).
    fn step(&self) -> Step {
        let at = self.answers.len();
        let q = &self.questions[at];
        let (i, n) = ((at + 1).to_string(), self.questions.len().to_string());
        Step::Choice {
            label: tr_args("tpl-merge-field", &[("key", q.key.as_str()), ("old", q.old.as_str()), ("new", q.new.as_str())]),
            options: merge_choice_options(q),
            header: tr_args("tpl-merge-header", &[("title", self.title.as_str()), ("i", i.as_str()), ("n", n.as_str())]),
            footer: self.summary.clone(),
        }
    }
}

impl ShaleApp {
    /// The keys that a merge asks nothing about and never changes: those an add-on owns (its layout's owned, identity and hash keys and the
    /// note property of its sinks, EXT-095) and the ids the host writes (TPL-077). `created:` is the merge's own rule.
    pub(crate) fn merge_owned(&self) -> Owned {
        let mut owned = Owned::default();
        let installer = self.addons_app.installer();
        for s in installer.installed().into_iter().filter(|s| self.cfg.enabled_addons.contains(&s.id)) {
            let Some(manifest) = installer.manifest(&s.id) else { continue };
            let name = crate::addon_settings::addon_name(manifest.name.as_deref(), &s.id);
            for layout in manifest.layouts() {
                layout.owned_keys.iter().chain(&layout.identity_keys).chain(layout.hash_key.iter()).for_each(|k| owned.key(k, &name));
                layout.owned_prefixes.iter().for_each(|p| owned.prefix(p, &name));
            }
            manifest.sinks.iter().filter_map(|sink| sink.note_property.as_deref()).for_each(|k| owned.key(k, &name));
        }
        HOST_KEYS.iter().for_each(|k| owned.key(k, &tr("tpl-merge-owner-shale")));
        owned
    }

    /// Ask the keys whose value differs, one step each (TPL-078): `title` is the first half of the header ("Insert "<template>"", then
    /// " · key <i> of <n> that differ"), `summary` the line under the choices. When all are answered, or one of the "all the rest" choices
    /// is, `done` gets one decision per question (`merge::decide`). Esc drops the flow and `done` never runs (TPL-080). With no question
    /// `done` runs at once; with no window to ask in every key is kept.
    pub(crate) fn ask_differing_keys(&mut self, title: String, questions: Vec<Question>, summary: String, done: MergeDone) {
        let n = questions.len();
        let Some(ctx) = self.ctx.clone().filter(|_| n > 0) else { return done(self, merge::decide(n, &[])) };
        let slot = Arc::new(Mutex::new(Some(Asking { title, questions, summary, answers: Vec::new(), done: Some(done) })));
        let held = slot.clone();
        self.register_palette_handler(SOURCE, Arc::new(move |app, flow| app.merge_questions(&held, flow)));
        let asking = palette::Flow::new(SOURCE, ASK, self.palette_context(&ctx));
        if self.palette.flow.is_some() {
            // started by the last answer of the template's own questions: that box goes on with these
            self.palette.begin(asking.clone());
            self.merge_questions(&slot, &asking);
        } else {
            self.run_palette_command(&ctx, asking);
        }
    }

    /// The handler of the merge questions (PAL-014): take the last answer, then ask the next key or finish.
    fn merge_questions(&mut self, slot: &Mutex<Option<Asking>>, flow: &palette::Flow) {
        let Some(mut asking) = slot.lock().ok().and_then(|mut s| s.take()) else { return };
        if let (Some(Answer::Choice(i)), Some(q)) = (flow.answers.last(), asking.questions.get(asking.answers.len())) {
            if let Some(choice) = merge::choices(q.is_list).get(*i) {
                asking.answers.push(*choice);
            }
        }
        let n = asking.questions.len();
        let all_the_rest = matches!(asking.answers.last(), Some(Choice::KeepRest | Choice::OverwriteRest));
        if all_the_rest || asking.answers.len() >= n {
            let decisions = merge::decide(n, &asking.answers);
            if let Some(done) = asking.done.take() {
                done(self, decisions);
            }
            return;
        }
        self.palette.ask(asking.step());
        if let Ok(mut s) = slot.lock() {
            *s = Some(asking);
        }
    }

    /// The template `name` expanded into the note of `at`: the body at the cursor, the front matter merged into the note's (TPL-076).
    /// A template with no front matter is inserted as it is (TPL-012).
    pub(super) fn insert_expanded(&mut self, name: &str, at: InsertAt, made: Expanded) {
        let (front, body) = merge::split(&made.text);
        if front.is_empty() {
            return self.put_template(at, made.text, made.cursor, None);
        }
        let plan = merge::plan(&at.seen, front, &self.merge_owned());
        let (body, cursor) = (body.to_string(), made.cursor.saturating_sub(front.len()));
        let (questions, summary) = (plan.questions(), plan.summary());
        let title = tr_args("tpl-merge-title", &[("template", name)]);
        self.ask_differing_keys(title, questions, summary, Box::new(move |app, decisions| app.put_template(at, body, cursor, Some((plan, decisions)))));
    }

    /// Put `body` into the note of `at` and, when `merged` is given, the front matter that the decisions make, as one undo step (TPL-080).
    /// The note must still be the one the person started in, open for editing and with the same text: else nothing is written (TPL-100).
    pub(super) fn put_template(&mut self, at: InsertAt, body: String, cursor: usize, merged: Option<(Plan, Vec<Decision>)>) {
        if let Some(why) = self.insert_blocked(&at.note) {
            return self.toast(why);
        }
        let same_vault = self.vault.as_ref().is_some_and(|v| v.root == at.root);
        let Some(text) = self.notes.get(&at.note).map(|d| d.text.clone()).filter(|t| same_vault && **t == *at.seen) else {
            return self.toast(tr("tpl-insert-changed"));
        };
        let front = merged.and_then(|(plan, decisions)| {
            let new = merge::apply(&text, &plan, &decisions);
            let old = merge::front_len(&text);
            let new_front = merge::split(&new).0;
            (new_front != &text[..old]).then(|| (old, new_front.to_string()))
        });
        let replace = at.replace;
        let (body, cursor) = merge::fit_at(&text, replace.start, &body, cursor);
        let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active) else { return };
        match front {
            Some(front) => tab.editor.insert_template_merged(&at.note, replace, body, cursor, front),
            None => tab.editor.insert_template(&at.note, replace, body, cursor),
        }
        if let Some(c) = &self.ctx {
            c.request_repaint();
        }
    }
}
