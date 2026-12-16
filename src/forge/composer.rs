//! The writes of the forge views (FRG-180 to FRG-187, #1335): the boxes for a comment, a new issue and a new pull request with their preview, the one-line confirms of
//! close, reopen and labels, the reactions, and what became of each write. The window's own sub-state is [`Composer`]; the views draw it through [`ui`].
//!
//! The rules that make a write safe, in the order the code follows them:
//!
//! - **Nothing leaves before the Send of the preview** (FRG-181): the only way to a [`ForgeCommand::Act`] is [`Composer::send`], and it takes the write out of the open
//!   preview or confirm (it moves it), so what is sent is exactly what was shown, and a second press finds no preview and does nothing (FRG-183). No key sends from a text box.
//! - **Saved before sent** (FRG-187): the draft with the mark `sending since` is written to disk first ([`drafts`]); if that fails, nothing is sent and the person is told.
//! - **Three outcomes** (FRG-183, FRG-185): done shows what the forge returned and refreshes the item; a refusal keeps the text and shows the forge's words; everything else
//!   is not known (`Unsure`): Send is off, and the person may look on the forge ([`ForgeCommand::ActLookup`]); nothing is sent or cleared by itself after that.
//! - **A text box is read-only while its write is in flight or not known**, so a draft that is typed on while a send is under way cannot exist and none is lost.

mod build;
mod ui;

pub use build::Fields;
pub use ui::{comment_box, item_actions, new_buttons, new_dialog, reactions_row};

use super::drafts::{self, Draft, Store};
use super::{Act, ActOutcome, Done, ForgeCommand, ItemKind, Lookup};
use crate::i18n::{tr, tr_args};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long after the last key a draft is written (counted on the clock of `scheduler`, which a test moves).
pub const DEBOUNCE: Duration = Duration::from_millis(800);
/// The most boxes the window holds in memory.
const MAX_ENTRIES: usize = 200;
/// The look for a write that was not answered starts this long before the first press (clocks differ), in seconds.
const LOOKBACK: i64 = 600;
/// The reactions of the forge feature, in the order they are offered.
pub const REACTIONS: [&str; 8] = ["+1", "-1", "laugh", "hooray", "confused", "heart", "rocket", "eyes"];

/// What a box is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Comment,
    NewIssue,
    NewPull,
    State,
    Labels,
    React,
}

impl Form {
    pub fn of(act: &Act) -> Form {
        match act {
            Act::Comment { .. } => Form::Comment,
            Act::CreateIssue { .. } => Form::NewIssue,
            Act::CreatePull { .. } => Form::NewPull,
            Act::SetState { .. } => Form::State,
            Act::SetLabels { .. } => Form::Labels,
            Act::React { .. } => Form::React,
        }
    }

    /// Whether the box holds a text that is kept as a draft.
    pub fn has_text(self) -> bool {
        matches!(self, Form::Comment | Form::NewIssue | Form::NewPull)
    }

    /// Whether the write is asked with one confirm line, not a preview (FRG-182).
    pub fn is_quick(self) -> bool {
        !self.has_text()
    }

    /// The word of the controls' names.
    pub fn word(self) -> &'static str {
        match self {
            Form::Comment => "comment",
            Form::NewIssue => "issue",
            Form::NewPull => "pull",
            Form::State => "state",
            Form::Labels => "labels",
            Form::React => "react",
        }
    }
}

/// Where a box is.
pub enum Phase {
    Editing,
    /// The preview is open: the write exactly as it will be sent.
    Preview {
        act: Act,
    },
    /// The one line that asks "Close raba/shale#1062?".
    Confirm {
        act: Act,
    },
    /// The write is on its way (press number `send`, first pressed at `since`).
    Sending {
        send: u64,
        since: i64,
        act: Act,
    },
    /// It is not known whether the write arrived. `lookup` is the number of a look that is on its way; `found` what the last look said.
    Unsure {
        act: Act,
        since: i64,
        why: String,
        lookup: Option<u64>,
        found: Option<Lookup>,
    },
}

/// One box: a target, what was typed, and where the write stands.
pub struct Entry {
    pub account: String,
    /// The write with no text: the repository and the target.
    pub template: Act,
    pub form: Form,
    pub fields: Fields,
    pub phase: Phase,
    /// Words about the last outcome or a refused click (the forge's own words are made safe).
    pub notice: Option<String>,
    /// Why the draft is not saved (the text stays in the box).
    pub save_problem: Option<String>,
    /// The first click of Send found something that looks like a secret (the start of it): the second click sends.
    pub secret_found: Option<String>,
    /// What the forge returned for the last write of this box.
    pub created: Option<Done>,
    key: String,
    dirty: Option<Instant>,
}

impl Entry {
    /// The person changed a field: the preview closes (what was shown is no longer what is typed), the draft is saved after the debounce.
    pub fn edited(&mut self) {
        self.dirty = Some(crate::scheduler::now());
        if matches!(self.phase, Phase::Preview { .. }) {
            self.phase = Phase::Editing;
        }
        self.secret_found = None;
        self.notice = None;
    }

    /// Whether the box is in the way of nothing: no text, no write, no words.
    fn idle(&self) -> bool {
        // (the labels editor is open because the person asked for it, whatever it holds)
        matches!(self.phase, Phase::Editing) && self.dirty.is_none() && self.notice.is_none() && self.form != Form::Labels && build::blank(self.form, &self.fields)
    }
}

/// What the views know of the account of a box.
#[derive(Clone, Debug, Default)]
pub struct Env {
    /// Seconds since 1970 now.
    pub now: i64,
    /// The account may write (FRG-007).
    pub write: bool,
    pub account_name: String,
    /// The host of the instance, as the preview names it.
    pub host: String,
    /// The labels the repository's items show, for choosing.
    pub labels: Vec<String>,
}

/// What a click in a box asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    Preview,
    ClosePreview,
    Send,
    Confirm,
    Cancel,
    Check,
    ClearFound,
    SendAgain,
    Discard,
    Dismiss,
}

/// A write that is done (or was found to be): the views show it and ask again for the item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    pub account: String,
    pub act: Act,
    pub done: Done,
}

/// The boxes of the window and the file of drafts they are kept in.
#[derive(Default)]
pub struct Composer {
    pub store: Store,
    entries: HashMap<String, Entry>,
    /// The press (or look) a number belongs to: the key of its box.
    sends: HashMap<u64, String>,
    next_send: u64,
    /// The new issue or pull request box that is open (a dialog): account, repository and what.
    pub new_open: Option<(String, String, Form)>,
    /// The items whose saved writes were looked up once (`account|repo|kind|number`): a write that was marked as sending before the window ended is shown as not known.
    resumed: std::collections::HashSet<String>,
}

impl Composer {
    #[cfg(test)]
    pub fn new(store: Store) -> Composer {
        Composer { store, ..Composer::default() }
    }

    /// The box for `template` of `account`, made (and its draft read from the file) when it is not there; its key. None when the window holds too many boxes.
    pub fn open(&mut self, account: &str, template: Act) -> Option<String> {
        let key = drafts::key_of(account, &template);
        if self.entries.contains_key(&key) {
            return Some(key);
        }
        if self.entries.len() >= MAX_ENTRIES {
            let idle = self.entries.iter().find(|(_, e)| e.idle()).map(|(k, _)| k.clone())?;
            self.entries.remove(&idle);
        }
        let mut entry =
            Entry { account: account.to_string(), form: Form::of(&template), fields: Fields::default(), phase: Phase::Editing, notice: None, save_problem: None, secret_found: None, created: None, key: key.clone(), dirty: None, template };
        match self.store.get(&key) {
            Ok(Some(draft)) => resume(&mut entry, draft),
            Ok(None) => {}
            Err(why) => entry.save_problem = Some(why),
        }
        self.entries.insert(key.clone(), entry);
        Some(key)
    }

    /// Brings back the writes of this item that the file holds (a reaction, a close or a labels change whose answer was not known when Shale ended), once.
    pub fn resume_item(&mut self, account: &str, repo: &str, kind: ItemKind, number: u64) {
        if !self.resumed.insert(format!("{account}|{repo}|{}|{number}", kind.key_word())) {
            return;
        }
        for draft in self.store.of_account(account).unwrap_or_default() {
            if draft.act.repo() == repo && draft.act.item() == Some((kind, number)) {
                self.open(account, draft.act);
            }
        }
    }

    #[cfg(test)]
    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.get(key)
    }

    pub fn entry_mut(&mut self, key: &str) -> Option<&mut Entry> {
        self.entries.get_mut(key)
    }

    /// The boxes of one item that are not just a button: a confirm, a labels editor, a write that is on its way or not known, words about the last one.
    pub fn quick_keys(&self, account: &str, repo: &str, kind: ItemKind, number: u64) -> Vec<String> {
        let mut keys: Vec<String> = self.entries.values().filter(|e| e.form.is_quick() && e.account == account && e.template.repo() == repo && e.template.item() == Some((kind, number)) && !e.idle()).map(|e| e.key.clone()).collect();
        keys.sort();
        keys
    }

    /// Opens the labels editor of an item with its labels as they are.
    pub fn edit_labels(&mut self, account: &str, template: Act, current: &[String]) {
        if let Some(key) = self.open(account, template) {
            if let Some(e) = self.entries.get_mut(&key) {
                if matches!(e.phase, Phase::Editing) {
                    e.fields.labels = current.join(", ");
                }
            }
        }
    }

    /// Asks the confirm line for `act` (close, reopen, a reaction after a send that was not known): nothing is sent by this.
    pub fn ask_confirm(&mut self, account: &str, act: Act) -> Option<String> {
        let key = self.open(account, act.clone())?;
        let e = self.entries.get_mut(&key)?;
        if matches!(e.phase, Phase::Editing) {
            e.phase = Phase::Confirm { act };
            e.notice = None;
        }
        Some(key)
    }

    /// A reaction: asked and sent by one click, as one press for exactly that reaction (FRG-182); the same rules as any write.
    pub fn quick_send(&mut self, account: &str, act: Act, env: &Env) -> Option<ForgeCommand> {
        let key = self.ask_confirm(account, act)?;
        self.send(&key, env)
    }

    /// What a click asked: the command to give the source, if the click was the one that sends or looks.
    pub fn apply(&mut self, key: &str, intent: Intent, env: &Env) -> Option<ForgeCommand> {
        match intent {
            Intent::Preview => self.preview(key),
            Intent::Send | Intent::Confirm => return self.send(key, env),
            Intent::ClosePreview | Intent::Cancel => self.close_preview(key),
            Intent::Check => return self.check(key),
            Intent::ClearFound => self.clear_found(key),
            Intent::SendAgain => self.send_again(key, env.now),
            Intent::Discard => self.discard(key),
            Intent::Dismiss => {
                self.entries.remove(key);
            }
        }
        None
    }

    /// Opens the preview (or, for labels, the confirm line) of what is typed.
    fn preview(&mut self, key: &str) {
        let Some(e) = self.entries.get_mut(key) else { return };
        if !matches!(e.phase, Phase::Editing) {
            return;
        }
        let act = build::act_of(&e.template, &e.fields);
        if let Some(why) = build::problem(&act) {
            e.notice = Some(tr(why));
            return;
        }
        e.notice = None;
        e.secret_found = None;
        e.phase = if e.form.is_quick() { Phase::Confirm { act } } else { Phase::Preview { act } };
    }

    fn close_preview(&mut self, key: &str) {
        let Some(e) = self.entries.get_mut(key) else { return };
        if matches!(e.phase, Phase::Preview { .. } | Phase::Confirm { .. }) {
            e.phase = Phase::Editing;
            e.secret_found = None;
            if e.form.is_quick() && e.form != Form::Labels {
                self.entries.remove(key);
            }
        }
    }

    /// The one way to a write (FRG-181, FRG-183, FRG-184): from an open preview or confirm, with the account allowed to write, the draft with its mark saved. A press
    /// that finds no preview (a second click, a key repeat) does nothing.
    pub fn send(&mut self, key: &str, env: &Env) -> Option<ForgeCommand> {
        let ready = self.store.ready();
        let e = self.entries.get_mut(key)?;
        let (Phase::Preview { act } | Phase::Confirm { act }) = &e.phase else { return None };
        let draft_act = act.clone();
        if !env.write {
            e.notice = Some(tr("forge-no-write"));
            return None;
        }
        if let Err(why) = ready {
            e.notice = Some(tr_args("forge-not-sent", &[("why", why.as_str())]));
            return None;
        }
        if matches!(e.phase, Phase::Preview { .. }) && e.secret_found.is_none() {
            if let Some(found) = build::texts(&draft_act).into_iter().find_map(super::secret::find) {
                e.secret_found = Some(found);
                return None;
            }
        }
        let draft = Draft { key: key.to_string(), account: e.account.clone(), act: draft_act.clone(), sending_since: Some(env.now), updated: env.now };
        if let Err(why) = self.store.put(draft) {
            e.notice = Some(tr_args("forge-not-sent", &[("why", why.as_str())]));
            return None;
        }
        let (Phase::Preview { act } | Phase::Confirm { act }) = std::mem::replace(&mut e.phase, Phase::Editing) else { return None };
        self.next_send += 1;
        let send = self.next_send;
        e.phase = Phase::Sending { send, since: env.now, act: draft_act };
        e.dirty = None;
        e.notice = None;
        e.secret_found = None;
        self.sends.insert(send, key.to_string());
        Some(ForgeCommand::Act { send, account: e.account.clone(), act })
    }

    /// The outcome of press `send`. Done gives what the views show.
    pub fn on_acted(&mut self, send: u64, outcome: ActOutcome) -> Option<Applied> {
        let key = self.sends.remove(&send)?;
        let e = self.entries.get_mut(&key)?;
        let Phase::Sending { send: sending, since, act } = &e.phase else { return None };
        if *sending != send {
            return None;
        }
        let (since, act) = (*since, act.clone());
        match outcome {
            ActOutcome::Done(done) => Some(self.finish(&key, act, done)),
            ActOutcome::Refused(why) => {
                self.refused(&key, &why);
                None
            }
            ActOutcome::Unsure(why) => {
                e.phase = Phase::Unsure { act, since, why: super::text::line(&why), lookup: None, found: None };
                None
            }
        }
    }

    /// The write is done: its own draft (exactly that one) is gone, the box is empty, and what the forge returned is kept.
    fn finish(&mut self, key: &str, act: Act, done: Done) -> Applied {
        let removed = self.store.remove(key);
        let account = self.entries.get(key).map(|e| e.account.clone()).unwrap_or_default();
        if self.entries.get(key).is_some_and(|e| e.form.is_quick()) {
            self.entries.remove(key);
        } else if let Some(e) = self.entries.get_mut(key) {
            e.fields = Fields { base: e.fields.base.clone(), ..Fields::default() };
            e.phase = Phase::Editing;
            e.dirty = None;
            e.save_problem = None;
            e.created = Some(done.clone());
            e.notice = Some(match removed {
                Ok(()) => tr("forge-sent"),
                Err(why) => tr_args("forge-sent-draft-left", &[("why", why.as_str())]),
            });
        }
        Applied { account, act, done }
    }

    /// Nothing changed on the forge: the text stays, the mark goes (the next save writes the draft without it), the forge's words are shown.
    fn refused(&mut self, key: &str, why: &str) {
        let words = tr_args("forge-refused", &[("why", super::text::line(why).as_str())]);
        let quick = self.entries.get(key).is_some_and(|e| e.form.is_quick());
        let removed = if quick { self.store.remove(key) } else { Ok(()) };
        let Some(e) = self.entries.get_mut(key) else { return };
        e.phase = Phase::Editing;
        e.notice = Some(words);
        if !quick {
            e.dirty = Some(crate::scheduler::now());
        } else if let Err(why) = removed {
            e.save_problem = Some(why);
        }
    }

    /// Looks on the forge for what the box wrote (FRG-183): one look at a time.
    pub fn check(&mut self, key: &str) -> Option<ForgeCommand> {
        let e = self.entries.get_mut(key)?;
        let Phase::Unsure { act, since, lookup, found, .. } = &mut e.phase else { return None };
        if lookup.is_some() {
            return None;
        }
        self.next_send += 1;
        let send = self.next_send;
        *lookup = Some(send);
        *found = None;
        self.sends.insert(send, key.to_string());
        Some(ForgeCommand::ActLookup { send, account: e.account.clone(), act: act.clone(), since: *since - LOOKBACK })
    }

    /// What the look found. A found write is shown in the views like a done one; the box stays until the person decides.
    pub fn on_looked(&mut self, send: u64, result: Lookup) -> Option<Applied> {
        let key = self.sends.remove(&send)?;
        let e = self.entries.get_mut(&key)?;
        let account = e.account.clone();
        let Phase::Unsure { act, lookup, found, .. } = &mut e.phase else { return None };
        if *lookup != Some(send) {
            return None;
        }
        *lookup = None;
        let applied = match &result {
            Lookup::Found(done) => Some(Applied { account, act: act.clone(), done: done.clone() }),
            _ => None,
        };
        *found = Some(result);
        applied
    }

    /// "It is there, clear the draft": the person says so after a look found it.
    fn clear_found(&mut self, key: &str) {
        let found = self.entries.get(key).is_some_and(|e| matches!(e.phase, Phase::Unsure { found: Some(Lookup::Found(_)), .. }));
        if found {
            self.discard(key);
        }
    }

    /// The person throws the text away (or says it is there): the draft goes, the box is empty. A write that is on its way is not touched.
    fn discard(&mut self, key: &str) {
        let Some(e) = self.entries.get(key) else { return };
        if matches!(e.phase, Phase::Sending { .. } | Phase::Unsure { lookup: Some(_), .. }) {
            return;
        }
        let result = self.store.remove(key);
        let Some(e) = self.entries.get_mut(key) else { return };
        if let Err(why) = result {
            e.notice = Some(why);
            return;
        }
        if e.form.is_quick() {
            self.entries.remove(key);
            return;
        }
        e.fields = Fields::default();
        e.phase = Phase::Editing;
        e.dirty = None;
        e.notice = None;
        e.save_problem = None;
    }

    /// "Send again" after a write that was not known: the mark is cleared on disk first, then the box can be previewed again (a quick action asks its confirm again).
    fn send_again(&mut self, key: &str, now: i64) {
        let Some(e) = self.entries.get(key) else { return };
        let Phase::Unsure { act, lookup: None, .. } = &e.phase else { return };
        let (act, quick, account) = (act.clone(), e.form.is_quick(), e.account.clone());
        let result = if quick { self.store.remove(key) } else { self.store.put(Draft { key: key.to_string(), account, act: act.clone(), sending_since: None, updated: now }) };
        let Some(e) = self.entries.get_mut(key) else { return };
        if let Err(why) = result {
            e.notice = Some(why);
            return;
        }
        e.notice = None;
        if quick {
            e.phase = Phase::Confirm { act };
        } else {
            e.fields = build::fields_of(&act);
            e.phase = Phase::Editing;
        }
    }

    /// Every frame: drafts whose last key is older than the debounce are written (a failure stays told and is tried again after the next debounce).
    pub fn tick(&mut self, now: Instant, unix: i64) {
        let due: Vec<String> = self.entries.values().filter(|e| e.dirty.is_some_and(|d| now.saturating_duration_since(d) >= DEBOUNCE)).map(|e| e.key.clone()).collect();
        for key in due {
            self.save(&key, unix);
        }
    }

    /// Writes every draft that waits (before the window ends).
    pub fn flush_all(&mut self, unix: i64) {
        let due: Vec<String> = self.entries.values().filter(|e| e.dirty.is_some()).map(|e| e.key.clone()).collect();
        for key in due {
            self.save(&key, unix);
        }
    }

    /// Whether a draft waits for its write (the window looks again soon).
    pub fn waiting(&self) -> bool {
        self.entries.values().any(|e| e.dirty.is_some())
    }

    fn save(&mut self, key: &str, unix: i64) {
        let Some(e) = self.entries.get_mut(key) else { return };
        if !e.form.has_text() || !matches!(e.phase, Phase::Editing | Phase::Preview { .. }) {
            e.dirty = None;
            return;
        }
        let result =
            if build::blank(e.form, &e.fields) { self.store.remove(key) } else { self.store.put(Draft { key: key.to_string(), account: e.account.clone(), act: build::act_of(&e.template, &e.fields), sending_since: None, updated: unix }) };
        match result {
            Ok(()) => {
                e.dirty = None;
                e.save_problem = None;
            }
            Err(why) => {
                e.dirty = Some(crate::scheduler::now());
                e.save_problem = Some(tr_args("forge-draft-not-saved", &[("why", why.as_str())]));
            }
        }
    }

    /// How many unsent texts an account has (FRG-010: the person is told before it is removed).
    pub fn drafts_of(&self, account: &str) -> usize {
        self.store.of_account(account).map_or(0, |d| d.len())
    }

    /// The account is removed: its drafts and boxes go. How many drafts there were.
    pub fn drop_account(&mut self, account: &str) -> usize {
        self.entries.retain(|_, e| e.account != account);
        self.sends.retain(|_, k| self.entries.contains_key(k));
        self.resumed.retain(|k| !k.starts_with(&format!("{account}|")));
        if self.new_open.as_ref().is_some_and(|(a, _, _)| a == account) {
            self.new_open = None;
        }
        self.store.remove_account(account).unwrap_or(0)
    }
}

/// A box made from the draft the file holds. A mark `sending since` says it is not known whether it arrived (FRG-183).
fn resume(e: &mut Entry, draft: Draft) {
    e.fields = build::fields_of(&draft.act);
    if let Some(since) = draft.sending_since {
        e.phase = Phase::Unsure { act: draft.act, since, why: tr("forge-unsure-restart"), lookup: None, found: None };
    }
}
