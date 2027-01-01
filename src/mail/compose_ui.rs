//! The compose window and the lists of drafts and outbox (ADR-0010, MAIL-126 to MAIL-136, MAIL-150,
//! MAIL-151): what is typed, how it is drawn, and the questions that are asked before a mail goes out
//! or a window is closed. The state changes that touch disk and the network are in `mail/ui.rs`.
//!
//! The compose view replaces the three panes of the mail view while a mail is being written. The body
//! is a plain multi-line text field (a mail is plain text; the note editor belongs to notes and a vault).

use crate::app::muted;
use crate::clickable::ComboBoxPointer;
use crate::config::Config;
use crate::keys::Action as KeyAction;
use crate::mail::compose::{Confirm, Draft, PrivateChoice};
use crate::mail::outbox::{DraftInfo, Item, State};
use crate::mail::ui::MailView;
use crate::markdown::private_count::{self, PrivateCount};
use crate::theme;
use eframe::egui::{self, Key, Modifiers, Pos2, Rect, RichText, Ui, UiBuilder, Vec2};
use std::path::PathBuf;
use std::time::Instant;

/// How long after the last keystroke the draft is saved (MAIL-130).
pub const AUTOSAVE_AFTER: std::time::Duration = std::time::Duration::from_millis(1500);

/// How many files of the vault the attach pickers list and search (MAIL-127, #1527). The picker filters the whole list again in
/// every frame and `ensure_mail_vault` makes it again whenever the vault changes, so both would grow with the vault in the window's
/// thread; a vault with more files says so in the picker instead (`VaultInfo::cut`).
pub const VAULT_LIST_MAX: usize = 50_000;

/// The first `max` of `files`, and whether there were more than that (`VaultInfo::cut`, #1527).
pub fn listed(files: impl IntoIterator<Item = (String, bool)>, max: usize) -> (Vec<(String, bool)>, bool) {
    let mut list: Vec<(String, bool)> = files.into_iter().take(max + 1).collect();
    let cut = list.len() > max;
    list.truncate(max);
    (list, cut)
}

/// The line of the pickers for a vault with more files than they list: the number is `VAULT_LIST_MAX`, with a comma between the thousands.
fn cut_note() -> String {
    let digits = VAULT_LIST_MAX.to_string();
    let mut number = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            number.push(',');
        }
        number.push(c);
    }
    format!("Only the first {number} files of this vault are searched. Any other file can be attached with a drag from the file list.")
}

/// What the mail view knows of the open vault, for attachments and for completing addresses.
#[derive(Clone, Debug, Default)]
pub struct VaultInfo {
    pub root: PathBuf,
    /// The vault's generation without the keys typed into the open note (PERF-050).
    pub generation: u64,
    /// The address books the people were read from.
    pub books: Vec<String>,
    /// Vault paths and whether the file is a note.
    pub files: Vec<(String, bool)>,
    /// The vault has more files than `files` holds (`VAULT_LIST_MAX`): the pickers say that only the first ones are searched.
    pub cut: bool,
    /// The vault files with text that is only in memory (vault-relative), as the app saw them this frame: none of them is attached (DATA-041).
    pub unsaved: Vec<PathBuf>,
    /// Name and e-mail address of the people notes.
    pub people: Vec<(String, String)>,
}

/// The address fields and the other text fields (for focus and completion).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    To,
    Cc,
    Bcc,
    Subject,
    Body,
}

impl Field {
    pub fn is_address(self) -> bool {
        matches!(self, Field::To | Field::Cc | Field::Bcc)
    }
    pub fn key(self) -> &'static str {
        match self {
            Field::To => "to",
            Field::Cc => "cc",
            Field::Bcc => "bcc",
            Field::Subject => "subject",
            Field::Body => "body",
        }
    }
}

/// A question the compose window waits for an answer to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Close with changes: keep the draft, or discard it?
    Close,
    /// Send anyway? (the first of these is shown)
    Confirm(Vec<Confirm>),
}

/// Choosing a file or a note of the vault to attach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picker {
    pub notes_only: bool,
    pub query: String,
}

/// A missing-attachment alert and whether the person hid it (it still stops sending).
pub struct AttAlertState {
    pub alert: crate::mail::outbox::AttAlert,
    pub dismissed: bool,
}

/// A copy of the open draft that is still in the folder of an account it was saved under before the sender was changed (MAIL-256).
pub struct OldCopy {
    pub account: String,
    /// The line in `Compose::notes` that tells why it waits, so that it is told once and taken away when the copy is.
    note: Option<String>,
}

pub struct Compose {
    pub draft: Draft,
    /// Counts every change the person made; 0 = untouched since it was opened.
    pub rev: u64,
    /// The revision that is on disk (None: nothing of this draft is on disk).
    pub saved_rev: Option<u64>,
    /// The account folder the draft files are in now (it changes when the sender does).
    pub saved_account: Option<String>,
    /// The copies under the accounts the draft was saved under before, that wait to be put away until the draft under `saved_account` is whole (MAIL-256).
    pub old_copies: Vec<OldCopy>,
    pub last_edit: Option<Instant>,
    /// Since when something is unsaved and what failed: the limit of the autosave and its waits after a failure (MAIL-130, #1458)
    pub retry: crate::scheduler::Retry,
    pub error: Option<String>,
    pub ask: Option<Ask>,
    /// Attachments that could not be read back from a saved draft, and the like.
    pub notes: Vec<String>,
    /// Attachments a cut-off replacement left missing; sending waits until each is restored or removed (MAIL-216).
    pub att_alerts: Vec<AttAlertState>,
    /// Completion candidates: name and address.
    pub contacts: Vec<(String, String)>,
    pub active: Option<Field>,
    pub suggest_cursor: usize,
    popup: Option<Rect>,
    /// The address field whose list of suggestions was closed with Esc (MAIL-262): typing, clicking or coming back to it opens it again.
    dismissed: Option<Field>,
    pub focus: Option<Field>,
    pub path: String,
    pub picker: Option<Picker>,
    /// When the draft was last saved (for "Saved").
    pub saved_at: Option<i64>,
    /// Signing or encrypting is going on in a job (ADR-0011); setting this flag cancels it. Nothing is editable meanwhile.
    pub crypting: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The keys found for the recipients in the local keyrings, and what they were looked up for (MAIL-192).
    pub keys: Vec<crate::mail::crypto::KeyLookup>,
    pub keys_for: Option<String>,
    /// What a lookup is waiting to start for (debounce) and since when; and whether one is running.
    pub keys_wanted: Option<(String, Instant)>,
    pub keys_running: bool,
    /// Where the window and the text of the body were drawn last: what a file dragged from the file list lands on (MAIL-246)
    pub drop_areas: Option<crate::file_drag::ComposeAreas>,
    /// What the notes among the attachments hold of comments and own versions, counted once for each attachment (by its bytes, `Arc::ptr_eq`), not for each
    /// frame (MAIL-127, #1482): the count of [`crate::markdown::private_count`], or `None` when the text cannot be read
    private: Vec<(std::sync::Arc<Vec<u8>>, Option<PrivateCount>)>,
    /// Drawn once already: what the fields undo to is of this mail (EDIT-511).
    drawn: bool,
    /// The notes from disk (a chosen file or a typed path) that hold comments or versions of the person's own and wait for the answer to what is attached of
    /// them (MAIL-253, #1491). They are no attachments of the draft, so a saved draft never holds an undecided file. While there is one, the mail cannot be sent or closed.
    pub disk_asks: Vec<crate::mail::disk_note::Question>,
    /// Files came while the mail was being signed or encrypted and stopped that job (MAIL-253): its error says so instead of "Cancelled.".
    pub stopped_by_files: bool,
}

/// Whether an attachment is a note by its name: `.md`, any case.
pub(crate) fn is_note_name(name: &str) -> bool {
    name.len() >= 3 && name.get(name.len() - 3..).is_some_and(|e| e.eq_ignore_ascii_case(".md"))
}

impl Compose {
    pub fn new(draft: Draft) -> Compose {
        Compose {
            draft,
            rev: 0,
            saved_rev: None,
            saved_account: None,
            old_copies: vec![],
            last_edit: None,
            retry: Default::default(),
            error: None,
            ask: None,
            notes: vec![],
            att_alerts: vec![],
            contacts: vec![],
            active: None,
            suggest_cursor: 0,
            popup: None,
            dismissed: None,
            focus: None,
            path: String::new(),
            picker: None,
            saved_at: None,
            crypting: None,
            keys: vec![],
            keys_for: None,
            keys_wanted: None,
            keys_running: false,
            drop_areas: None,
            private: vec![],
            drawn: false,
            disk_asks: vec![],
            stopped_by_files: false,
        }
    }

    /// Count what the notes among the attachments of the draft **as they are now** hold (MAIL-127, #1482): the bytes that go out, whichever way they came
    /// (Attach note, the vault, a drop, a path, a draft opened again, a forwarded mail). An attachment whose bytes were counted before is not counted again,
    /// and one that is gone is forgotten.
    pub fn refresh_private(&mut self) {
        let mut old = std::mem::take(&mut self.private);
        let mut now: Vec<(std::sync::Arc<Vec<u8>>, Option<PrivateCount>)> = vec![];
        for a in self.draft.attachments.iter().filter(|a| is_note_name(&a.name)) {
            if now.iter().any(|(d, _)| std::sync::Arc::ptr_eq(d, &a.data)) {
                continue;
            }
            let seen = match old.iter().position(|(d, _)| std::sync::Arc::ptr_eq(d, &a.data)) {
                Some(i) => old.swap_remove(i).1,
                // an unreadable text stays as it is (a warning only, MAIL-127, #1486); never silent, never the text
                None => crate::mail::compose::note_text_for_count(&a.data).ok().map(|text| private_count::count(&text)),
            };
            now.push((a.data.clone(), seen));
        }
        self.private = now;
    }

    /// One line for each note among the attachments that holds a comment or an own version (or a mark in doubt): `Plan.md: This note holds …`. Never the text.
    /// A note from disk that the person decided about says what was chosen (MAIL-253): "attached without 2 comments and 1 version of your own" only while the bytes
    /// really hold none, "the whole note is attached, with …" for the whole note; in every other case the normal warning. Call [`Compose::refresh_private`] first.
    pub fn private_notices(&self) -> Vec<String> {
        let line = |a: &crate::mail::compose::Att| {
            let seen = &self.private.iter().find(|(d, _)| std::sync::Arc::ptr_eq(d, &a.data))?.1;
            let words = match (seen, a.choice) {
                (None, _) => Some("Shale could not check this note for comments and versions of your own. It is sent as it is.".to_string()),
                (Some(c), Some(PrivateChoice::Stripped { comments, versions })) if c.comments == 0 && c.versions == 0 && c.doubt.is_none() => private_count::phrase(comments, versions).map(|l| format!("attached without {l}.")),
                (Some(c), Some(PrivateChoice::Whole)) if c.doubt.is_none() => private_count::phrase(c.comments, c.versions).map(|l| format!("the whole note is attached, with {l}.")),
                (Some(c), _) => c.words(),
            };
            words.map(|w| format!("{}: {w}", a.name))
        };
        self.draft.attachments.iter().filter(|a| is_note_name(&a.name)).filter_map(line).collect()
    }

    /// The words that stop sending and closing while a note from disk waits for its answer (MAIL-253), `None` when none does.
    pub fn undecided_words(&self) -> Option<String> {
        self.disk_asks.first().map(|q| format!("Decide first what is attached of “{}”.", q.name()))
    }

    /// The fields have the same names for every mail: what they would undo to is dropped when a mail is drawn for the first time (EDIT-511).
    fn forget_undo_of_the_last(&mut self, ctx: &egui::Context) {
        if !std::mem::replace(&mut self.drawn, true) {
            [Field::To, Field::Cc, Field::Bcc, Field::Subject, Field::Body].into_iter().for_each(|f| crate::field_select::forget_undo(ctx, field_id(f)));
        }
    }

    /// What the key lookup is about: the standard and the addresses.
    pub fn keys_signature(&self) -> String {
        let addrs: Vec<String> = crate::mail::crypto::recipients_of(&self.draft).into_iter().map(|a| a.0).collect();
        format!("{:?}|{}", self.draft.standard, addrs.join(","))
    }

    /// A draft that was saved before: its files are on disk and match what is shown.
    pub fn from_saved(draft: Draft, now: i64) -> Compose {
        let mut c = Compose::new(draft);
        c.saved_rev = Some(0);
        c.saved_account = Some(c.draft.account.clone());
        c.saved_at = Some(now);
        c
    }

    /// The draft is on disk under `account` now (MAIL-256). The account it was saved under before holds an old copy that waits to be put away (nothing is
    /// forgotten when the sender is changed several times); the account it is under now holds none, also when it was an old copy before (the sender was changed back).
    pub fn saved_under(&mut self, account: &str) {
        if let Some(prev) = self.saved_account.replace(account.to_string()) {
            if prev != account && !self.old_copies.iter().any(|o| o.account == prev) {
                self.old_copies.push(OldCopy { account: prev, note: None });
            }
        }
        let notes = &mut self.notes;
        self.old_copies.retain(|o| {
            if o.account != account {
                return true;
            }
            if let Some(n) = &o.note {
                notes.retain(|x| x != n);
            }
            false
        });
    }

    /// Every account folder an old copy of the draft may be in (the ones that wait, and the one it was last saved under when that is not `except`).
    pub fn old_accounts(&self, except: &str) -> Vec<String> {
        let mut out: Vec<String> = self.old_copies.iter().map(|o| o.account.clone()).collect();
        if let Some(a) = self.saved_account.clone() {
            if !out.contains(&a) {
                out.push(a);
            }
        }
        out.retain(|a| a != except);
        out
    }

    /// Look at the old copies again (MAIL-256): each one is put away when the draft under `saved_account` is whole, checked on disk. One that is not put away
    /// stays, and the window says why once (a line in `notes`, as long as the reason is the same); the line goes when the copy does. Cheap when no copy waits.
    /// `titles` holds the names of the accounts that the words use (the account id when one is not in it); the state keeps the ids.
    pub fn settle_old_copies(&mut self, ob: &crate::mail::outbox::Outbox, date: &str, titles: &std::collections::HashMap<String, String>) {
        if self.old_copies.is_empty() {
            return;
        }
        let Some(here) = self.saved_account.clone() else { return };
        let title = |id: &str| titles.get(id).cloned().unwrap_or_else(|| id.to_string());
        let id = self.draft.id.clone();
        let mut waiting = vec![];
        for mut o in std::mem::take(&mut self.old_copies) {
            let words = match ob.retire_draft(&o.account, &here, &id, date) {
                Ok(crate::mail::outbox::Retired::Done) => None,
                Ok(crate::mail::outbox::Retired::Kept(names)) => {
                    let list = names.iter().map(|n| format!("“{n}”")).collect::<Vec<_>>().join(", ");
                    Some(format!(
                        "The attachment {list} could not be read, so it is not in the saved draft under “{}”. The old draft stays as it is under “{}”. Attach the file again or remove it, and the old draft is put away.",
                        title(&here),
                        title(&o.account)
                    ))
                }
                Err(e) => Some(format!(
                    "The old draft under “{}” could not be moved to the trash: {e}. Shale tries again at the next save. Until then it, or a part of it, may still be in the folder {}.",
                    title(&o.account),
                    ob.drafts_folder(&o.account).display()
                )),
            };
            if o.note != words {
                if let Some(n) = o.note.take() {
                    self.notes.retain(|x| *x != n);
                }
                if let Some(w) = &words {
                    self.notes.push(w.clone());
                }
                o.note = words.clone();
            }
            if words.is_some() {
                waiting.push(o);
            }
        }
        self.old_copies = waiting;
    }

    pub fn touch(&mut self) {
        self.rev += 1;
        self.last_edit = Some(crate::scheduler::now());
        self.error = None;
    }

    /// Is there anything in the draft that the person would miss?
    pub fn has_content(&self) -> bool {
        let d = &self.draft;
        !(d.to.trim().is_empty() && d.cc.trim().is_empty() && d.bcc.trim().is_empty() && d.subject.trim().is_empty() && d.attachments.is_empty() && body_is_empty(d))
    }

    /// Changes that are not on disk.
    pub fn unsaved(&self) -> bool {
        self.saved_rev != Some(self.rev) && (self.rev > 0 || self.saved_rev.is_some())
    }

    /// Is the draft due for the autosave at `now`? It has changes that are not on disk, no question is open over it, no send has begun
    /// (the mail is on its way to the outbox: a draft saved now would come back as a stale one), and either 1.5 s have passed since the
    /// last change or 5 s since the first change that is not saved, whichever is first; after a failed save later, by the waits of
    /// [`crate::scheduler::backoff`] (MAIL-130, #1458). Looks at the draft first, so that "since when" is known.
    pub fn autosave_due(&mut self, now: Instant) -> bool {
        let last = self.last_edit.unwrap_or(now);
        self.retry.look(self.unsaved(), last);
        self.unsaved() && self.ask.is_none() && self.crypting.is_none() && now >= self.retry.due(last, AUTOSAVE_AFTER, crate::app::autosave_limit())
    }

    pub fn add_attachment(&mut self, a: crate::mail::compose::Att) -> Result<(), String> {
        if self.draft.attachment_bytes() + a.data.len() > crate::mail::compose::MAX_ATTACHMENTS_TOTAL {
            return Err(format!("The attachments together may not be bigger than {} MB", crate::mail::compose::MAX_ATTACHMENTS_TOTAL >> 20));
        }
        self.draft.attachments.push(a);
        self.touch();
        Ok(())
    }
}

/// A body of nothing, or of only a signature block or an attribution line, is empty for "is there anything to lose".
fn body_is_empty(d: &Draft) -> bool {
    let before_sig: Vec<&str> = d.body.lines().take_while(|l| l.trim_end() != "--").collect();
    before_sig.iter().all(|l| l.trim().is_empty())
}

/// The part of an address field after the last comma: what is being typed.
pub fn current_token(text: &str) -> &str {
    text.rsplit([',', ';']).next().unwrap_or("").trim_start()
}

/// Replace the token being typed by a chosen address (`Name <a@b>`), and add the comma and space for the next one.
pub fn complete(text: &str, choice: &str) -> String {
    let cut = text.rfind([',', ';']).map(|i| i + 1).unwrap_or(0);
    let head = text[..cut].trim_end();
    if head.is_empty() {
        format!("{choice}, ")
    } else {
        format!("{head} {choice}, ")
    }
}

/// `Name <address>` or the bare address.
pub fn mailbox_text(name: &str, addr: &str) -> String {
    let n = name.trim();
    if n.is_empty() || n.eq_ignore_ascii_case(addr) {
        addr.to_string()
    } else if n.contains([',', '"', '<', '>', '(', ')', ';', ':', '@', '\\']) {
        format!("\"{}\" <{addr}>", n.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        format!("{n} <{addr}>")
    }
}

/// The best candidates for what is typed: names and addresses that contain every word, those that start with it first.
pub fn suggestions(contacts: &[(String, String)], typed: &str, already: &str, limit: usize) -> Vec<(String, String)> {
    let have: Vec<String> = crate::mail::compose::split_list(already).iter().filter_map(|p| crate::mail::compose::bare_address(p)).collect();
    shale_people::suggest(contacts, typed, limit, |c| have.contains(&c.1.to_lowercase()))
}

fn rec(rects: &mut Vec<(String, Rect)>, key: impl Into<String>, r: &egui::Response) {
    rects.push((key.into(), r.rect));
}

pub(crate) fn field_id(f: Field) -> egui::Id {
    egui::Id::unique(("mail-compose", f.key()))
}

/// The key under which "Choose files…" asks the file picker for the files to attach (MAIL-137).
const ATTACH_PICK: &str = "mail-attach";

/// What the compose view asks for.
#[derive(Default)]
pub struct ComposeOut {
    pub send: bool,
    pub save: bool,
    pub close: bool,
    pub keep_and_close: bool,
    pub discard_and_close: bool,
    pub cancel_ask: bool,
    pub confirm_yes: bool,
    pub attach_path: bool,
    /// the files the person chose with "Choose files…" (MAIL-137)
    pub attach_files: Vec<PathBuf>,
    pub attach_vault: Option<String>,
    pub remove_att: Option<usize>,
    /// The alert of a missing attachment (by file name): restore the old file, remove the attachment, hide the alert.
    pub att_restore: Option<String>,
    pub att_remove_missing: Option<String>,
    pub att_dismiss: Option<String>,
    pub account: Option<String>,
    /// Stop the signing or encrypting that is going on.
    pub cancel_crypt: bool,
    /// The answer to a question about a note from disk (MAIL-253): its place in `Compose::disk_asks` and what was chosen.
    pub disk_answer: Option<(usize, DiskAnswer)>,
    /// Esc, the ✕ or "Do not attach any of them": leave out every note that still waits.
    pub disk_cancel_all: bool,
}

/// What one click decides about a note from disk that holds comments or versions of the person's own (MAIL-253).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskAnswer {
    Stripped,
    Whole,
    Cancel,
}

/// The Send button: disabled while a question is open or the mail is asked about, with the reason on hover (MAIL-253).
fn send_button(ui: &mut Ui, c: &Compose, asking: bool, rects: &mut Vec<(String, Rect)>, out: &mut ComposeOut) {
    let undecided = c.undecided_words();
    let r = ui.add_enabled(!asking && undecided.is_none(), egui::Button::new(RichText::new("Send").strong()));
    rec(rects, "mail:compose:send", &r);
    let r = match undecided {
        Some(words) => r.on_disabled_hover_text(words),
        None => r.on_hover_text("Send (Ctrl+Enter). The mail waits in the outbox for a few seconds, so you can still take it back."),
    };
    if r.clicked() {
        out.send = true;
    }
}

/// The Sign / Encrypt toggles, the standard and the key found for every recipient (MAIL-192, MAIL-193). Only the local keyrings
/// are asked; a missing key is said, never fetched.
fn security_row(ui: &mut Ui, c: &mut Compose, acct: Option<&crate::config::MailAccount>, consent: bool, label_w: f32, rects: &mut Vec<(String, Rect)>, touched: &mut bool) {
    use crate::config::CryptoStandard::{OpenPgp, Smime};
    let has = |s| acct.is_some_and(|a| !a.key_for(s).is_empty());
    let standards: Vec<_> = [OpenPgp, Smime].into_iter().filter(|s| has(*s)).collect();
    ui.horizontal_wrapped(|ui| {
        ui.add_sized([label_w, 20.0], egui::Label::new(muted("Security")));
        if standards.is_empty() {
            crate::theme::prose(ui, muted("To sign or encrypt, choose a key in the account settings (Encryption)."));
            return;
        }
        if !standards.contains(&c.draft.standard) {
            c.draft.standard = standards[0];
            c.draft.sign = false;
            c.draft.encrypt = false;
        }
        if standards.len() > 1 {
            for s in &standards {
                let r = crate::clickable::pointer(ui.radio(c.draft.standard == *s, s.label()));
                rec(rects, format!("mail:compose:std:{s:?}"), &r);
                if r.clicked() && c.draft.standard != *s {
                    c.draft.standard = *s;
                    *touched = true;
                }
            }
        } else {
            crate::theme::prose(ui, muted(standards[0].label()));
        }
        let r = crate::clickable::pointer(ui.checkbox(&mut c.draft.sign, "Sign"));
        rec(rects, "mail:compose:sign", &r);
        if r.on_hover_text("Sign the mail with your key: the recipient can check it is from you and was not changed").changed() {
            *touched = true;
        }
        let r = crate::clickable::pointer(ui.add_enabled(consent, egui::Checkbox::new(&mut c.draft.encrypt, "Encrypt")));
        rec(rects, "mail:compose:encrypt", &r);
        let r = if consent {
            r.on_hover_text("Encrypt for every recipient (Cc and Bcc too) and for you, so the copy in Sent stays readable")
        } else {
            r.on_disabled_hover_text("Switch encryption on in the settings first (the Sent copy is kept decrypted on this computer)")
        };
        if r.changed() {
            *touched = true;
        }
    });
    if c.draft.encrypt && !standards.is_empty() {
        let now_sig = c.keys_signature();
        let fresh = c.keys_for.as_ref() == Some(&now_sig);
        for (i, (addr, _bcc)) in crate::mail::crypto::recipients_of(&c.draft).into_iter().enumerate() {
            let found = c.keys.iter().find(|k| k.address == addr);
            let (text, color) = match (fresh, found) {
                (_, Some(k)) if k.error.is_some() => (format!("{addr}: {}", k.error.clone().unwrap_or_default()), theme::palette().link_missing),
                (true, Some(k)) => match &k.key {
                    Some(key) => (format!("{addr}: key found ({}; {}; {})", key.label(), key.trust_words(), crate::mail::ui::short_fingerprint(&key.fingerprint)), theme::palette().tag),
                    None => (format!("{addr}: no key: this mail cannot be encrypted for them (import their key)"), theme::palette().link_missing),
                },
                _ => (format!("{addr}: looking for a key…"), theme::palette().muted),
            };
            ui.horizontal(|ui| {
                ui.add_space(label_w + 4.0);
                let r = ui.label(RichText::new(text).color(color));
                rec(rects, format!("mail:compose:key:{i}"), &r);
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_space(label_w + 4.0);
            let mut notes = vec!["Also encrypted for you, so the copy in Sent can be read. The subject and the addresses of an encrypted mail are not encrypted.".to_string()];
            if c.draft.standard == Smime && !c.draft.bcc.trim().is_empty() {
                notes.push("S/MIME shows every recipient's certificate in the message: people can tell who was on Bcc.".into());
            } else if !c.draft.bcc.trim().is_empty() {
                notes.push("Bcc recipients are hidden recipients: the others cannot see their keys.".into());
            }
            crate::theme::hint(ui, notes.join(" "));
        });
    }
}

/// The error, the notes, the private notices and the alerts of missing attachments above the fields of the compose view (MAIL-127, MAIL-216, MAIL-217).
fn compose_notices(ui: &mut Ui, c: &mut Compose, rects: &mut Vec<(String, Rect)>, out: &mut ComposeOut) {
    if let Some(e) = &c.error {
        ui.label(RichText::new(e.as_str()).color(theme::palette().link_missing));
    }
    for n in &c.notes {
        ui.label(RichText::new(n.as_str()).color(theme::palette().link_missing));
    }
    // the comments and own versions of a note that goes out as a file: said, from the attachments as they are now (MAIL-127, #1482)
    c.refresh_private();
    for (i, n) in c.private_notices().iter().enumerate() {
        let r = ui.label(RichText::new(n.as_str()).color(theme::palette().warn));
        rec(rects, format!("mail:compose:att-private:{i}"), &r);
    }
    // an attachment that a cut-off replacement left missing (MAIL-216, MAIL-217)
    for (i, al) in c.att_alerts.iter().enumerate() {
        if al.dismissed {
            continue;
        }
        ui.label(RichText::new(al.alert.message()).color(theme::palette().link_missing));
        ui.horizontal(|ui| {
            if al.alert.trash_present {
                let r = ui.small_button("Restore the old file");
                rec(rects, format!("mail:compose:att-restore:{i}"), &r);
                if r.clicked() {
                    out.att_restore = Some(al.alert.file.clone());
                }
            }
            let r = ui.small_button("Remove the attachment");
            rec(rects, format!("mail:compose:att-alert-remove:{i}"), &r);
            if r.clicked() {
                out.att_remove_missing = Some(al.alert.file.clone());
            }
            let r = ui.small_button("Dismiss");
            rec(rects, format!("mail:compose:att-dismiss:{i}"), &r);
            if r.clicked() {
                out.att_dismiss = Some(al.alert.file.clone());
            }
        });
    }
}

impl MailView {
    /// Take what a paste offers: files and pictures are handed to the window, which copies them into the vault and attaches them. Files that
    /// cannot be attached for their size are refused before anything is copied.
    fn paste_attachments(&mut self, ctx: &egui::Context, body: Rect) {
        use crate::media::clipboard::{claim, submit, Claim};
        use crate::media::paste_in::{Item, Request, To};
        // nothing is attached while the draft is asked about or encrypted, or from where the keys are not
        if self.kbd.elsewhere || !crate::media::clipboard::focus_in(ctx, body) {
            return;
        }
        let Some(c) = self.compose.as_mut().filter(|c| c.ask.is_none() && c.crypting.is_none()) else { return };
        let to = To::Mail { draft: c.draft.id.clone() };
        match claim(ctx, crate::media::clipboard_image) {
            Some(Claim::Files(files)) => {
                let size: u64 = files.iter().filter_map(|f| std::fs::symlink_metadata(f).ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
                let limit = crate::mail::compose::MAX_ATTACHMENTS_TOTAL;
                if size.saturating_add(c.draft.attachment_bytes() as u64) > limit as u64 {
                    c.error = Some(format!("The attachments together may not be bigger than {} MB", limit >> 20));
                } else {
                    submit(ctx, Request { item: Item::Files(files), to });
                }
            }
            Some(Claim::Pictures(pictures)) => {
                for picture in pictures {
                    match picture {
                        Ok(img) => submit(ctx, Request { item: Item::Picture(img), to: to.clone() }),
                        Err(e) => c.error = Some(format!("Could not paste the picture: {e}")),
                    }
                }
            }
            None => {}
        }
    }

    /// The compose view, after what a paste offers was taken: files and pictures are copied into the vault and attached (MEDIA-033).
    pub(super) fn compose_area(&mut self, ui: &mut Ui, cfg: &Config, body: Rect, rects: &mut Vec<(String, Rect)>) -> ComposeOut {
        if let Some(c) = self.compose.as_mut() {
            c.forget_undo_of_the_last(ui.ctx());
        }
        self.paste_attachments(ui.ctx(), body);
        self.compose_view(ui, cfg, body, rects)
    }

    /// Draw the compose view into `body` (replacing the three panes). Returns what was asked for.
    pub fn compose_view(&mut self, ui: &mut Ui, cfg: &Config, body: Rect, rects: &mut Vec<(String, Rect)>) -> ComposeOut {
        let mut out = ComposeOut::default();
        let ctx = ui.ctx().clone();
        // keys first, so a text field does not see Ctrl+Enter or Esc (MAIL-150); neither is read where the keys are
        // not this view's: the mail would be sent or put away while the person works elsewhere
        let (send_key, esc) = (!self.kbd.elsewhere && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)), !self.kbd.elsewhere && !egui::Popup::is_any_open(&ctx) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)));
        // Esc while a file of the file list is dragged over the window cancels the drag, not the window (EDIT-216)
        let esc = esc && !crate::file_drag::cancel_drag(&ctx);
        let crypting = self.compose.as_ref().is_some_and(|c| c.crypting.is_some());
        let asking = self.compose.as_ref().is_some_and(|c| c.ask.is_some()) || crypting;
        if send_key && !asking {
            out.send = true;
        }
        if esc {
            if asking {
                out.cancel_ask = true;
            } else if self.compose.as_ref().is_some_and(|c| !c.disk_asks.is_empty()) {
                // the question about a note from disk: Esc leaves it out (MAIL-253)
                out.disk_cancel_all = true;
            } else if self.compose.as_ref().is_some_and(|c| c.picker.is_some()) {
                if let Some(c) = self.compose.as_mut() {
                    c.picker = None;
                }
            } else if !self.compose.as_mut().is_some_and(Compose::dismiss_list) {
                out.close = true;
            }
        }
        let consent = self.consent;
        let acct = self.compose.as_ref().and_then(|c| cfg.mail_accounts.iter().find(|a| a.id == c.draft.account)).cloned();
        let accounts: Vec<(String, String)> = cfg.mail_accounts.iter().map(|a| (a.id.clone(), if a.name.is_empty() { a.host.clone() } else { a.name.clone() })).collect();
        // the account of a draft that is not in the settings: it is named as such in From, never as the first account (MAIL-255)
        let away_title = self.compose.as_ref().filter(|c| !accounts.iter().any(|a| a.0 == c.draft.account)).map(|c| format!("Not in the settings: {}", self.account_title(&c.draft.account)));
        let have_vault = self.vault.is_some();
        let Some(c) = self.compose.as_mut() else { return out };
        ui.painter().line_segment([body.left_top(), body.right_top()], egui::Stroke::new(1.0, theme::palette().border));
        ui.scope_builder(UiBuilder::new().max_rect(body.shrink2(Vec2::new(18.0, 10.0))), |ui| {
            ui.set_clip_rect(body.intersect(ui.clip_rect()));
            let mut touched = false;
            ui.horizontal(|ui| {
                send_button(ui, c, asking, rects, &mut out);
                let r = ui.add_enabled(!asking, egui::Button::new("Save draft"));
                rec(rects, "mail:compose:save", &r);
                if r.on_hover_text("Drafts are also saved by themselves after a pause").clicked() {
                    out.save = true;
                }
                let r = ui.add_enabled(!asking, egui::Button::new("Close"));
                rec(rects, "mail:compose:close", &r);
                if r.on_hover_text("Close (Esc). If there are changes you are asked whether to keep the draft.").clicked() {
                    out.close = true;
                }
                ui.add_space(8.0);
                if crypting {
                    ui.label(RichText::new("Signing / encrypting… (a passphrase or PIN dialog may open)").color(theme::palette().text));
                    let r = ui.button("Cancel");
                    rec(rects, "mail:compose:crypt-cancel", &r);
                    if r.on_hover_text("Stop: the mail stays here, nothing is sent (Esc)").clicked() {
                        out.cancel_crypt = true;
                    }
                }
                let status = if c.unsaved() {
                    "Not saved yet".to_string()
                } else if let Some(t) = c.saved_at {
                    format!("Draft saved {}", crate::time::full_date(t).split(' ').nth(1).unwrap_or(""))
                } else {
                    String::new()
                };
                crate::theme::hint(ui, status);
            });
            compose_notices(ui, c, rects, &mut out);
            ui.add_space(4.0);
            // nothing is editable while GnuPG works: what is signed is what was typed
            ui.add_enabled_ui(!crypting, |ui| {
                egui::ScrollArea::vertical().id_salt("mail-compose-scroll").auto_shrink([false, false]).show(ui, |ui| {
                    let label_w = 64.0;
                    // From
                    ui.horizontal(|ui| {
                        ui.add_sized([label_w, 20.0], egui::Label::new(muted("From")));
                        let from = format!(
                            "{}{}",
                            if c.draft.from_name.is_empty() { String::new() } else { format!("{} ", c.draft.from_name) },
                            if c.draft.from_addr.is_empty() { "(no address: see the account settings)".to_string() } else { format!("<{}>", c.draft.from_addr) }
                        );
                        if accounts.len() > 1 || (away_title.is_some() && !accounts.is_empty()) {
                            let cur = accounts.iter().find(|a| a.0 == c.draft.account).map(|a| a.1.clone()).or_else(|| away_title.clone()).unwrap_or_default();
                            let r = egui::ComboBox::from_id_salt("mail-compose-account").selected_text(format!("{cur}  ·  {from}")).show_pointer(ui, |ui| {
                                for (id, name) in &accounts {
                                    let r = ui.selectable_label(&c.draft.account == id, name.clone());
                                    rec(rects, format!("mail:compose:account:{id}"), &r);
                                    if r.clicked() {
                                        out.account = Some(id.clone());
                                    }
                                }
                            });
                            rec(rects, "mail:compose:from", &r.response);
                        } else {
                            ui.label(RichText::new(from).color(theme::palette().text));
                        }
                    });
                    for f in [Field::To, Field::Cc, Field::Bcc] {
                        c.address_field(ui, f, label_w, rects, &mut touched);
                    }
                    ui.horizontal(|ui| {
                        ui.add_sized([label_w, 20.0], egui::Label::new(muted("Subject")));
                        let r = ui.add(egui::TextEdit::singleline(&mut c.draft.subject).id(field_id(Field::Subject)).desired_width(f32::INFINITY));
                        rec(rects, "mail:compose:subject", &r);
                        if c.focus == Some(Field::Subject) {
                            r.request_focus();
                            c.focus = None;
                        }
                        if r.changed() {
                            touched = true;
                        }
                        if r.has_focus() {
                            c.active = None;
                        }
                    });
                    security_row(ui, c, acct.as_ref(), consent, label_w, rects, &mut touched);
                    // attachments
                    if !c.draft.attachments.is_empty() {
                        for (i, a) in c.draft.attachments.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.add_space(label_w + 4.0);
                                ui.label(RichText::new(format!("📎 {}", a.name)).color(theme::palette().text));
                                crate::theme::hint(ui, crate::mail::ui::size_text(a.data.len() as u64));
                                let r = ui.small_button("Remove");
                                rec(rects, format!("mail:compose:att-remove:{i}"), &r);
                                if r.clicked() {
                                    out.remove_att = Some(i);
                                }
                            });
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(label_w + 4.0);
                        crate::theme::hint(ui, "Attach a file:");
                        let r = ui.add(egui::TextEdit::singleline(&mut c.path).desired_width(260.0).hint_text("path of a file on this computer"));
                        rec(rects, "mail:compose:att-path", &r);
                        let go = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        let b = ui.small_button("Attach");
                        rec(rects, "mail:compose:att-add", &b);
                        if (b.clicked() || go) && !c.path.trim().is_empty() {
                            out.attach_path = true;
                        }
                        let b = ui.small_button("Choose files…");
                        rec(rects, "mail:compose:att-browse", &b);
                        if b.on_hover_text("Choose one or more files on this computer").clicked() {
                            crate::file_picker::ask(ui.ctx(), ATTACH_PICK, crate::file_picker::Request::files("Attach files").button("Attach"));
                        }
                        if let Some(picked) = crate::file_picker::take(ui.ctx(), ATTACH_PICK) {
                            out.attach_files = picked.paths;
                        }
                        let b = ui.add_enabled(have_vault, egui::Button::new("From vault…").small());
                        rec(rects, "mail:compose:att-vault", &b);
                        if b.on_hover_text("A file of the open vault, also from the media folder").clicked() {
                            c.picker = Some(Picker { notes_only: false, query: String::new() });
                        }
                        let b = ui.add_enabled(have_vault, egui::Button::new("Attach note…").small());
                        rec(rects, "mail:compose:att-note", &b);
                        if b.on_hover_text("The markdown text of a note, as a .md file").clicked() {
                            c.picker = Some(Picker { notes_only: true, query: String::new() });
                        }
                    });
                    ui.add_space(4.0);
                    let h = ui.available_height().max(240.0);
                    // (as `add_sized` does it, but with the text box's output: its text and where it was laid out)
                    let size = Vec2::new(ui.available_width(), h);
                    // (while a note from disk waits for its answer Tab leaves the text of the mail, so that it reaches the buttons of the question, MAIL-253)
                    let shown = ui
                        .allocate_ui_with_layout(size, egui::Layout::centered_and_justified(ui.layout().main_dir()), |ui| {
                            egui::TextEdit::multiline(&mut c.draft.body).id(field_id(Field::Body)).desired_width(f32::INFINITY).lock_focus(c.disk_asks.is_empty()).show(ui)
                        })
                        .inner;
                    let r = shown.response;
                    c.drop_areas = Some(crate::file_drag::ComposeAreas { frame: ctx.cumulative_frame_nr(), window: body, body: r.rect, text: (shown.galley, shown.galley_pos) });
                    rec(rects, "mail:compose:body", &r);
                    if c.focus == Some(Field::Body) {
                        r.request_focus();
                        // the cursor goes to the top: a new mail starts above its signature, an answer is typed above or below the quote
                        if let Some(mut st) = egui::text_edit::TextEditState::load(ui.ctx(), field_id(Field::Body)) {
                            let end = if c.draft.kind == crate::mail::compose::Kind::New { 0 } else { c.draft.body.find("\n-- \n").map(|i| c.draft.body[..i].chars().count()).unwrap_or_else(|| c.draft.body.chars().count()) };
                            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(end))));
                            st.store(ui.ctx(), field_id(Field::Body));
                        }
                        c.focus = None;
                    }
                    if r.changed() {
                        touched = true;
                    }
                    if r.has_focus() {
                        c.active = None;
                    }
                })
            });
            if touched {
                c.touch();
            }
        });
        // completion of the address being typed
        self.suggest_popup(&ctx, rects);
        self.compose_dialogs(&ctx, rects, &mut out);
        out
    }

    fn suggest_popup(&mut self, ctx: &egui::Context, rects: &mut Vec<(String, Rect)>) {
        let Some(c) = self.compose.as_mut() else { return };
        c.popup = None;
        let Some(f) = c.active.filter(|f| f.is_address()) else { return };
        let list = c.open_list(f);
        if list.is_empty() {
            return;
        }
        c.suggest_cursor = c.suggest_cursor.min(list.len() - 1);
        let mut chosen: Option<usize> = None;
        let Some(rect) = rects.iter().rev().find(|r| r.0 == format!("mail:compose:{}", f.key())).map(|r| r.1) else { return };
        let area = egui::Area::new(egui::Id::unique("mail-suggest")).order(egui::Order::Foreground).fixed_pos(Pos2::new(rect.min.x, rect.max.y + 2.0)).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(rect.width().min(420.0));
                for (i, (n, a)) in list.iter().enumerate() {
                    let label = if n.is_empty() { a.clone() } else { format!("{n}  <{a}>") };
                    let r = ui.selectable_label(i == c.suggest_cursor, label);
                    rects.push((format!("mail:suggest:{i}"), r.rect));
                    if r.clicked() {
                        chosen = Some(i);
                    }
                }
            });
        });
        c.popup = Some(area.response.rect);
        if let Some(i) = chosen {
            c.take_suggestion(ctx, f, &list[i]);
            c.focus = Some(f);
        }
    }

    /// The questions: keep or discard on close, send anyway, and the picker for vault files and notes.
    fn compose_dialogs(&mut self, ctx: &egui::Context, rects: &mut Vec<(String, Rect)>, out: &mut ComposeOut) {
        let vault = self.vault.clone();
        let Some(c) = self.compose.as_mut() else { return };
        if let Some(ask) = c.ask.clone() {
            let title = match &ask {
                Ask::Close => "Keep this draft?",
                Ask::Confirm(_) => "Send this mail?",
            };
            let resp = crate::dialog::Dialog::new("compose-ask", title).width(420.0).non_modal().show(ctx, |ui| match &ask {
                Ask::Close => {
                    crate::theme::prose(ui, muted("You have written something that is not sent. A kept draft is saved and can be opened from Drafts; a discarded one is moved to the mail trash folder (nothing is deleted)."));
                    ui.horizontal(|ui| {
                        let r = ui.button(RichText::new("Keep draft").strong());
                        rec(rects, "mail:compose:keep", &r);
                        if r.clicked() {
                            out.keep_and_close = true;
                        }
                        let r = ui.button("Discard");
                        rec(rects, "mail:compose:discard", &r);
                        if r.clicked() {
                            out.discard_and_close = true;
                        }
                        let r = ui.button("Keep writing");
                        rec(rects, "mail:compose:keep-writing", &r);
                        if r.clicked() {
                            out.cancel_ask = true;
                        }
                    });
                }
                Ask::Confirm(list) => {
                    let q = list.first().map(|q| q.question()).unwrap_or("");
                    ui.label(q);
                    ui.horizontal(|ui| {
                        let r = ui.button("Send anyway");
                        rec(rects, "mail:compose:confirm-yes", &r);
                        if r.clicked() {
                            out.confirm_yes = true;
                        }
                        let r = ui.button("Back to the mail");
                        rec(rects, "mail:compose:confirm-no", &r);
                        if r.clicked() {
                            out.cancel_ask = true;
                        }
                    });
                }
            });
            // the ✕ in the title bar: back to the mail, as "Keep writing" / "Back to the mail"
            if resp.should_close() {
                out.cancel_ask = true;
            }
        }
        disk_window(ctx, c, rects, out);
        if let (Some(p), Some(v)) = (c.picker.as_mut(), vault) {
            let mut close = false;
            let title = if p.notes_only { "Attach a note" } else { "Attach a file from the vault" };
            let resp = crate::dialog::Dialog::new("compose-picker", title).width(420.0).non_modal().show(ctx, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut p.query).desired_width(f32::INFINITY).hint_text("type to filter"));
                rec(rects, "mail:picker:query", &r);
                r.request_focus();
                let q = p.query.to_lowercase();
                let hits: Vec<&(String, bool)> = v.files.iter().filter(|(f, note)| (!p.notes_only || *note) && q.split_whitespace().all(|w| f.to_lowercase().contains(w))).take(14).collect();
                for (i, (f, _)) in hits.iter().enumerate() {
                    let b = ui.selectable_label(false, f.as_str());
                    rec(rects, format!("mail:picker:{i}"), &b);
                    if b.clicked() {
                        out.attach_vault = Some(f.clone());
                    }
                }
                if hits.is_empty() {
                    ui.label(muted("Nothing matches."));
                }
                if v.cut {
                    ui.label(muted(cut_note()));
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
            });
            close |= resp.should_close();
            if close {
                c.picker = None;
            }
        }
    }
}

/// The window of the questions about notes from disk (MAIL-253): one section for each, one click decides a file.
fn disk_window(ctx: &egui::Context, c: &Compose, rects: &mut Vec<(String, Rect)>, out: &mut ComposeOut) {
    if c.disk_asks.is_empty() {
        return;
    }
    let enabled = c.crypting.is_none();
    let mut answer = None;
    let mut all = false;
    let asks = &c.disk_asks;
    // (the title holds no text of the note, nor its name)
    let resp = crate::dialog::Dialog::new("compose-disk-note", "What should go with this note?").width(520.0).non_modal().show(ctx, |ui| {
        for (i, q) in asks.iter().enumerate() {
            if i > 0 {
                ui.separator();
            }
            ui.push_id(("mail-disk-note", i), |ui| disk_question(ui, i, q, enabled, asks.len() > 1, rects, &mut answer));
        }
        if asks.len() > 1 {
            ui.separator();
            let r = ui.add_enabled(enabled, egui::Button::new("Do not attach any of them"));
            rec(rects, "mail:compose:disk:cancel-all", &r);
            if r.clicked() {
                all = true;
            }
        }
    });
    // the ✕ in the title bar: leave out what is open, as Esc
    if all || resp.should_close() {
        out.disk_cancel_all = true;
    } else {
        out.disk_answer = answer;
    }
}

/// One note from disk that waits for its answer: its name, what it holds (kind, lines and text of each part, the text cut when it is very long), why no copy
/// without the parts is offered, and the buttons. No widget holds the text in its id or its key (MAIL-253).
fn disk_question(ui: &mut Ui, i: usize, q: &crate::mail::disk_note::Question, enabled: bool, many: bool, rects: &mut Vec<(String, Rect)>, answer: &mut Option<(usize, DiskAnswer)>) {
    use crate::mail::disk_note::{part_label, shown_text, Offer};
    ui.label(RichText::new(q.name()).strong().color(theme::palette().text));
    if let Some(summary) = q.summary() {
        crate::theme::prose(ui, muted(summary));
    }
    if let Some(words) = q.doubt_words() {
        crate::theme::prose(ui, RichText::new(words).color(theme::palette().warn));
    }
    let (listed, rest) = q.listed();
    if !listed.is_empty() {
        egui::ScrollArea::vertical().id_salt("mail-disk-parts").max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
            for p in listed {
                ui.label(RichText::new(part_label(p)).strong());
                let (text, more) = shown_text(p);
                ui.add(egui::Label::new(RichText::new(text).monospace()).wrap());
                if more > 0 {
                    crate::theme::hint(ui, format!("… and {more} more characters that are not shown here."));
                }
            }
            if rest > 0 {
                crate::theme::hint(ui, format!("… and {rest} more parts that are not listed here."));
            }
        });
    }
    if let Some(reason) = q.reason() {
        crate::theme::prose(ui, muted(reason));
    }
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if matches!(q.offer, Offer::Stripped(_)) {
            let r = ui.add_enabled(enabled, egui::Button::new(RichText::new("Attach without them").strong()));
            rec(rects, format!("mail:compose:disk:{i}:strip"), &r);
            if r.on_hover_text("Attach a copy of the note without its comments and versions of your own. The file on your disk is not changed.").clicked() {
                *answer = Some((i, DiskAnswer::Stripped));
            }
        }
        let r = ui.add_enabled(enabled, egui::Button::new("Attach the whole note"));
        rec(rects, format!("mail:compose:disk:{i}:whole"), &r);
        let whole_tip = if q.parts.is_empty() { "Attach the note as it is" } else { "Attach the note as it is: the parts listed above go to the recipient with it" };
        if r.on_hover_text(whole_tip).clicked() {
            *answer = Some((i, DiskAnswer::Whole));
        }
        let r = ui.add_enabled(enabled, egui::Button::new(if many { "Do not attach" } else { "Cancel" }));
        rec(rects, format!("mail:compose:disk:{i}:cancel"), &r);
        if r.clicked() {
            *answer = Some((i, DiskAnswer::Cancel));
        }
    });
    if let Some(e) = &q.error {
        ui.label(RichText::new(e.as_str()).color(theme::palette().link_missing));
    }
}

impl Compose {
    fn popup_open(&self) -> bool {
        self.popup.is_some()
    }

    fn address(&mut self, f: Field) -> &mut String {
        match f {
            Field::To => &mut self.draft.to,
            Field::Cc => &mut self.draft.cc,
            _ => &mut self.draft.bcc,
        }
    }

    /// The suggestions listed under the address field `f` now; none while a question or a picker is open or Esc closed the list.
    fn open_list(&mut self, f: Field) -> Vec<(String, String)> {
        if self.ask.is_some() || self.picker.is_some() || self.dismissed == Some(f) {
            return vec![];
        }
        let text = self.address(f).clone();
        suggestions(&self.contacts, current_token(&text), &text, 6)
    }

    /// Esc with a list on screen closes it and keeps the text; false when there is none.
    fn dismiss_list(&mut self) -> bool {
        if self.active.is_none() || !self.popup_open() {
            return false;
        }
        self.dismissed = self.active;
        true
    }

    /// Put the suggestion in place of the word being typed, with the cursor at the end of the field.
    fn take_suggestion(&mut self, ctx: &egui::Context, f: Field, (name, address): &(String, String)) {
        let text = self.address(f);
        *text = complete(text, &mailbox_text(name, address));
        let end = text.chars().count();
        self.touch();
        self.suggest_cursor = 0;
        let id = field_id(f);
        if let Some(mut st) = egui::text_edit::TextEditState::load(ctx, id) {
            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(end))));
            st.store(ctx, id);
        }
    }

    /// The keys of the open list, taken before the field is drawn so that it does not see them (MAIL-262): ↑ ↓ move, Enter and Tab take the
    /// marked suggestion. Shift+Tab still goes back.
    fn suggest_keys(&mut self, ui: &mut Ui, f: Field) {
        if !ui.memory(|m| m.has_focus(field_id(f))) {
            return;
        }
        let list = self.open_list(f);
        if list.is_empty() {
            return;
        }
        // (asked first: a Tab without modifiers in the pattern takes Shift+Tab too)
        if ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab)) {
            ui.memory_mut(|m| m.move_focus(egui::FocusDirection::Previous));
            return;
        }
        let (up, down, enter, tab) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowUp), i.consume_key(Modifiers::NONE, Key::ArrowDown), i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Tab)));
        if up {
            self.suggest_cursor = self.suggest_cursor.saturating_sub(1);
        }
        if down {
            self.suggest_cursor += 1;
        }
        self.suggest_cursor = self.suggest_cursor.min(list.len() - 1);
        if enter || tab {
            self.take_suggestion(ui.ctx(), f, &list[self.suggest_cursor]);
        }
    }

    /// One of the To, Cc and Bcc rows.
    fn address_field(&mut self, ui: &mut Ui, f: Field, label_w: f32, rects: &mut Vec<(String, Rect)>, touched: &mut bool) {
        ui.horizontal(|ui| {
            ui.add_sized(
                [label_w, 20.0],
                egui::Label::new(muted(match f {
                    Field::To => "To",
                    Field::Cc => "Cc",
                    _ => "Bcc",
                })),
            );
            self.suggest_keys(ui, f);
            let id = field_id(f);
            let hint = if f == Field::Bcc { "hidden recipients (never shown in the mail)" } else { "names or addresses, separated by commas" };
            let r = ui.add(egui::TextEdit::singleline(self.address(f)).id(id).desired_width(f32::INFINITY).hint_text(hint));
            rec(rects, format!("mail:compose:{}", f.key()), &r);
            if self.focus == Some(f) {
                r.request_focus();
                self.focus = None;
            }
            if r.changed() {
                *touched = true;
            }
            if (r.changed() || r.clicked() || r.gained_focus()) && self.dismissed == Some(f) {
                self.dismissed = None;
            }
            if r.has_focus() {
                self.active = Some(f);
            }
            // While the list is open Tab and Esc are the field's: egui would move the focus or drop it before the next frame can take the key.
            let open = !self.open_list(f).is_empty();
            ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: open, horizontal_arrows: true, vertical_arrows: true, escape: open }));
        });
    }
}

// ---------------------------------------------------------------- drafts and outbox lists

/// Which local list is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalView {
    Drafts(String),
    Outbox(String),
}

/// What the lists of drafts and outbox ask for.
#[derive(Default)]
pub struct LocalOut {
    pub open_draft: Option<(String, String)>,
    pub select: Option<(String, String)>,
    pub undo: Option<(String, String)>,
    pub retry: Option<(String, String)>,
    pub send_again: Option<(String, String)>,
    pub edit: Option<(String, String)>,
    pub discard: Option<(String, String)>,
    pub discard_draft: Option<(String, String)>,
}

/// "in 7 s" for a mail that waits.
pub fn wait_text(send_after: i64, now: i64) -> String {
    let left = send_after - now;
    if left <= 0 {
        "sending now".to_string()
    } else {
        format!("sent in {left} s")
    }
}

impl MailView {
    /// The row that Tab moved to is framed like the pane that has the keyboard (MAIL-073)
    /// and becomes the cursor, so the mail keys act on it; the mail keys know it as the row that
    /// has the focus (`Kbd::row_focus`).
    pub(crate) fn tab_focus(&mut self, ui: &Ui, r: &egui::Response, key: &str, i: usize, rects: &mut Vec<(String, Rect)>) {
        if r.has_focus() {
            ui.painter().rect_stroke(r.rect.shrink(1.0), 0, egui::Stroke::new(2.0, theme::palette().accent), egui::StrokeKind::Inside);
            rects.push((format!("{key}:{i}"), r.rect));
            self.kbd.row_focus = Some(r.id);
            if r.gained_focus() {
                self.cursor = Some(i);
            }
        }
    }

    /// The middle pane when Drafts or Outbox is open.
    pub fn local_list(&mut self, ui: &mut Ui, now: i64, rects: &mut Vec<(String, Rect)>, out: &mut LocalOut) {
        let Some(view) = self.local_view.clone() else { return };
        match view {
            LocalView::Drafts(account) => {
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(RichText::new(format!("Drafts  ·  {}", self.account_title(&account))).color(theme::palette().muted));
                });
                let list: Vec<DraftInfo> = self.local_drafts.iter().filter(|d| d.account == account).cloned().collect();
                let damage = self.damage_line("drafts", &account);
                damage_label(ui, damage.as_deref());
                if list.is_empty() && damage.is_none() {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(muted("No drafts."));
                    });
                }
                for (i, d) in list.iter().enumerate() {
                    let r = ui.add(
                        egui::Button::selectable(
                            false,
                            RichText::new(format!(
                                "{}\n{}  ·  saved {}",
                                if d.subject.trim().is_empty() { "(no subject)" } else { d.subject.as_str() },
                                if d.to.trim().is_empty() { "(no recipient)" } else { d.to.as_str() },
                                crate::time::full_date(d.saved)
                            )),
                        )
                        .min_size(Vec2::new(ui.available_width(), 44.0)),
                    );
                    rec(rects, format!("mail:draft:{i}"), &r);
                    self.tab_focus(ui, &r, "mail:draft-focus", i, rects);
                    if self.cursor == Some(i) {
                        ui.painter().rect_filled(r.rect, 0, theme::palette().accent.gamma_multiply(0.25));
                    }
                    if r.clicked() {
                        out.open_draft = Some((d.account.clone(), d.id.clone()));
                    }
                    if r.secondary_clicked() {
                        self.open_menu_at(crate::mail::keys::MenuTarget::Draft(i), ui.input(|i| i.pointer.interact_pos()).unwrap_or(r.rect.center()));
                    }
                }
            }
            LocalView::Outbox(account) => {
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(RichText::new(format!("Outbox  ·  {}", self.account_title(&account))).color(theme::palette().muted));
                });
                let list: Vec<Item> = self.local_items.iter().filter(|i| i.account == account).cloned().collect();
                let damage = self.damage_line("outbox", &account);
                damage_label(ui, damage.as_deref());
                if list.is_empty() && damage.is_none() {
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        ui.label(muted("Nothing waits to be sent."));
                    });
                }
                for (i, it) in list.iter().enumerate() {
                    let selected = self.outbox_sel.as_ref() == Some(&(it.account.clone(), it.id.clone()));
                    let state = match it.state {
                        State::Queued if self.waits_for_person(it) => "waits for you: not sent".to_string(),
                        State::Queued => wait_text(it.send_after, now),
                        s => s.label().to_string(),
                    };
                    let color = match it.state {
                        State::Failed | State::Unsure => theme::palette().link_missing,
                        State::Queued if self.waits_for_person(it) => theme::palette().link_missing,
                        _ => theme::palette().text,
                    };
                    let r = ui.add(
                        egui::Button::selectable(selected, RichText::new(format!("{}\n{}  ·  {state}", if it.subject.trim().is_empty() { "(no subject)" } else { it.subject.as_str() }, it.recipients.join(", "))).color(color))
                            .min_size(Vec2::new(ui.available_width(), 44.0)),
                    );
                    rec(rects, format!("mail:outbox:{i}"), &r);
                    self.tab_focus(ui, &r, "mail:outbox-focus", i, rects);
                    if self.cursor == Some(i) {
                        ui.painter().rect_filled(r.rect, 0, theme::palette().accent.gamma_multiply(0.25));
                    }
                    if r.clicked() {
                        out.select = Some((it.account.clone(), it.id.clone()));
                    }
                }
            }
        }
    }

    /// The reading pane when an outbox entry is selected: what happened and what can be done.
    pub fn outbox_detail(&mut self, ui: &mut Ui, now: i64, rects: &mut Vec<(String, Rect)>, out: &mut LocalOut) {
        let Some(sel) = self.outbox_sel.clone() else {
            ui.add_space(30.0);
            crate::text_select::label(ui, egui::Label::new(crate::theme::spaced(ui, muted("Select a mail of the outbox to see what happened to it."))).wrap());
            return;
        };
        let Some(it) = self.local_items.iter().find(|i| (i.account.clone(), i.id.clone()) == sel).cloned() else {
            ui.add_space(30.0);
            crate::text_select::label(ui, egui::Label::new(muted("That mail is not in the outbox any more.")));
            return;
        };
        let region = egui::Id::unique(("mail-outbox-text", &it.account, &it.id));
        egui::ScrollArea::vertical().id_salt("mail-outbox-detail").auto_shrink([false, false]).show(ui, |ui| {
            crate::text_select::region(ui, region, |ui| {
                let key = (it.account.clone(), it.id.clone());
                crate::text_select::label(ui, egui::Label::new(RichText::new(if it.subject.trim().is_empty() { "(no subject)" } else { it.subject.as_str() }).heading().color(theme::palette().text_strong)));
                crate::text_select::label(ui, egui::Label::new(crate::theme::spaced(ui, muted(format!("From {}  ·  to {}", it.from, it.recipients.join(", "))))).wrap());
                ui.add_space(6.0);
                match it.state {
                    State::Queued => {
                        if self.waits_for_person(&it) {
                            crate::text_select::label(ui, egui::Label::new(RichText::new("This mail waits for you.").size(theme::subheading_size()).color(theme::palette().link_missing)));
                            crate::text_select::label(
                                ui,
                                egui::Label::new(crate::theme::spaced(
                                    ui,
                                    muted("It is not sent by itself: its mail account is not in Shale's settings, or Shale could not mark it as waiting yet. Take it back into the editor to change it."),
                                ))
                                .wrap(),
                            );
                        } else {
                            crate::text_select::label(ui, egui::Label::new(RichText::new(format!("Waiting: {}.", wait_text(it.send_after, now))).color(theme::palette().text)));
                        }
                        let r = self.key_button(ui, "Undo send", KeyAction::MAIL_UNDO_SEND);
                        rec(rects, "mail:outbox:undo", &r);
                        if r.on_hover_text(self.tip("Take the mail back into the editor", KeyAction::MAIL_UNDO_SEND)).clicked() {
                            out.undo = Some(key.clone());
                        }
                    }
                    State::Sending => {
                        crate::text_select::label(ui, egui::Label::new(RichText::new("Sending…").color(theme::palette().text)));
                    }
                    State::Sent => {
                        crate::text_select::label(ui, egui::Label::new(RichText::new("Sent.").color(theme::palette().text)));
                        let r = self.key_button(ui, "Dismiss", KeyAction::MAIL_DELETE);
                        rec(rects, "mail:outbox:discard", &r);
                        if r.on_hover_text(self.tip("Move this record to the mail trash folder; the mail itself is in Sent", KeyAction::MAIL_DELETE)).clicked() {
                            out.discard = Some(key.clone());
                        }
                    }
                    State::Failed => {
                        crate::text_select::label(ui, egui::Label::new(RichText::new("This mail was not sent.").size(theme::subheading_size()).color(theme::palette().link_missing)));
                        crate::text_select::label(ui, egui::Label::new(crate::theme::spaced(ui, muted(it.error.clone().unwrap_or_default()))).wrap());
                        let away = self.is_away(&it.account);
                        ui.horizontal_wrapped(|ui| {
                            for (k, label, slot, action, tip) in [
                                ("mail:outbox:retry", "Retry", 0, KeyAction::MAIL_RETRY, self.tip("Send the mail again", KeyAction::MAIL_RETRY)),
                                ("mail:outbox:edit", "Edit", 1, KeyAction::MAIL_EDIT, self.tip("Take the mail back into the editor", KeyAction::MAIL_EDIT)),
                                ("mail:outbox:discard", "Discard", 2, KeyAction::MAIL_DELETE, self.tip("Remove this mail from the outbox", KeyAction::MAIL_DELETE)),
                            ] {
                                // Retry is off for an account that is not in the settings, with the reason (MAIL-255)
                                let off = away && slot == 0;
                                let r = self.key_button_on(ui, !off, label, action);
                                rec(rects, k, &r);
                                let r = if off { r.on_disabled_hover_text(crate::mail::ui::AWAY_NO_SEND) } else { r.on_hover_text(tip) };
                                if r.clicked() {
                                    match slot {
                                        0 => out.retry = Some(key.clone()),
                                        1 => out.edit = Some(key.clone()),
                                        _ => out.discard = Some(key.clone()),
                                    }
                                }
                            }
                        });
                    }
                    State::Unsure => {
                        self.outbox_unsure(ui, &it, &key, rects, out);
                    }
                    State::Undone => {
                        crate::text_select::label(ui, egui::Label::new(muted("Taken back.")));
                    }
                }
                ui.add_space(6.0);
                ui.separator();
                crate::text_select::label(ui, egui::Label::new(crate::theme::spaced(ui, muted(it.draft.body.clone()))).wrap());
            })
        });
    }

    /// The detail of an outbox entry whose sending ended without an answer: what is not known, and Send again, Edit and Discard.
    fn outbox_unsure(&self, ui: &mut Ui, it: &Item, key: &(String, String), rects: &mut Vec<(String, Rect)>, out: &mut LocalOut) {
        crate::text_select::label(ui, egui::Label::new(RichText::new("This mail may have been sent.").size(theme::subheading_size()).color(theme::palette().link_missing)));
        crate::text_select::label(ui, egui::Label::new(RichText::new("Shale does not know whether the server received it: the connection ended before the server answered. Check your Sent folder (on the server or in another program). If it is there, discard this entry; if it is not, send it again.").color(theme::palette().text)));
        if let Some(e) = &it.error {
            crate::text_select::label(ui, egui::Label::new(crate::theme::spaced(ui, RichText::new(e.clone()).color(theme::palette().muted))).wrap());
        }
        let away = self.is_away(&it.account);
        ui.horizontal_wrapped(|ui| {
            for (k, label, slot, action, tip) in [
                ("mail:outbox:send-again", "Send again", 0, KeyAction::MAIL_RETRY, self.tip("Send the mail again, after you looked in Sent", KeyAction::MAIL_RETRY)),
                ("mail:outbox:edit", "Edit", 1, KeyAction::MAIL_EDIT, self.tip("Take the mail back into the editor", KeyAction::MAIL_EDIT)),
                ("mail:outbox:discard", "Discard", 2, KeyAction::MAIL_DELETE, self.tip("Remove this mail from the outbox", KeyAction::MAIL_DELETE)),
            ] {
                let off = away && slot == 0;
                let r = self.key_button_on(ui, !off, label, action);
                rec(rects, k, &r);
                let r = if off { r.on_disabled_hover_text(crate::mail::ui::AWAY_NO_SEND) } else { r.on_hover_text(tip) };
                if r.clicked() {
                    match slot {
                        0 => out.send_again = Some(key.clone()),
                        1 => out.edit = Some(key.clone()),
                        _ => out.discard = Some(key.clone()),
                    }
                }
            }
        });
    }

    /// The name of an account for the lists: its name in the settings (as seen in this run), else the sender address of one of its mails or
    /// drafts (an account that is not in the settings, MAIL-255), else its id.
    pub(crate) fn account_title(&self, id: &str) -> String {
        if let Some(n) = self.account_names.get(id) {
            return n.clone();
        }
        let from = self.local_items.iter().find(|i| i.account == id).map(|i| i.from.clone()).or_else(|| self.local_drafts.iter().find(|d| d.account == id).map(|d| d.from.clone()));
        from.filter(|f| !f.trim().is_empty()).unwrap_or_else(|| id.to_string())
    }
}

/// A strip above the panes while a mail waits in the outbox: the countdown and Undo (MAIL-134).
/// A mail that waits for the person (its account is not in the settings) is not in it: it is not sent, so no countdown promises it (MAIL-255).
pub fn queued_text(items: &[Item], now: i64, waits_for_person: impl Fn(&Item) -> bool) -> Option<(String, String, String)> {
    items
        .iter()
        .filter(|i| i.state == State::Queued && i.send_after > now && !waits_for_person(i))
        .max_by_key(|i| i.created)
        .map(|i| (i.account.clone(), i.id.clone(), format!("“{}” will be sent {}.", if i.subject.trim().is_empty() { "(no subject)" } else { i.subject.as_str() }, wait_text(i.send_after, now).replace("sent ", ""))))
}

/// The line above a list for what cannot be read (#1516): plain text in the warning colour, wrapped and selectable, so the path can be copied.
/// It offers nothing that deletes, moves, repairs or sends.
fn damage_label(ui: &mut Ui, words: Option<&str>) {
    let Some(words) = words else { return };
    ui.horizontal_wrapped(|ui| {
        ui.add_space(10.0);
        ui.add(egui::Label::new(RichText::new(words).color(theme::palette().link_missing)).wrap().selectable(true));
    });
}

/// A colour for the unsure and failed entries of the folder list.
pub fn attention(items: &[Item], account: &str) -> bool {
    items.iter().any(|i| i.account == account && matches!(i.state, State::Failed | State::Unsure))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MAIL-127, #1527
    // Take `take(max + 1)` back to `take(max)` in `listed` and a list of exactly `max + 1` files is not told to be cut: this fails.
    #[test]
    fn mail_127_the_vault_list_is_cut_only_above_its_limit() {
        let files = |n: usize| (0..n).map(|i| (format!("f{i}.md"), true));
        let (list, cut) = listed(files(3), 3);
        assert_eq!((list.len(), cut), (3, false), "a vault of exactly the limit is not cut");
        let (list, cut) = listed(files(4), 3);
        assert_eq!((list.len(), cut), (3, true), "one file more is cut");
        assert_eq!(list.last().map(|f| f.0.as_str()), Some("f2.md"), "the first files are kept");
        let (list, cut) = listed(files(0), 3);
        assert_eq!((list.len(), cut), (0, false));
    }

    // spec: MAIL-127, #1527
    // Take the comma grouping out of `cut_note` and the line says "50000": this fails.
    #[test]
    fn mail_127_the_line_of_a_cut_list_names_the_limit() {
        assert_eq!(VAULT_LIST_MAX, 50_000);
        assert!(cut_note().starts_with("Only the first 50,000 files of this vault are searched."), "{}", cut_note());
    }

    // spec: MAIL-128
    #[test]
    fn completion_replaces_the_word_being_typed_and_skips_what_is_already_there() {
        let contacts = vec![("Bob Builder".to_string(), "bob@x.de".to_string()), ("Carol".to_string(), "carol@y.de".to_string()), ("".to_string(), "bobby@z.de".to_string()), ("Müller, Hans".to_string(), "h@x.de".to_string())];
        assert_eq!(current_token("a@b.de, bo"), "bo");
        assert_eq!(current_token("bo"), "bo");
        assert_eq!(current_token("a@b.de, "), "");
        let s = suggestions(&contacts, "bo", "", 6);
        assert_eq!(s.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), vec!["bob@x.de", "bobby@z.de"]);
        assert_eq!(suggestions(&contacts, "b", "", 6), vec![], "one letter is too little");
        assert_eq!(suggestions(&contacts, "x.de", "", 6).len(), 2, "by address too");
        assert_eq!(suggestions(&contacts, "builder bob", "", 6).len(), 1, "every word, any order");
        assert_eq!(suggestions(&contacts, "bo", "Bob Builder <bob@x.de>, bo", 6).iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), vec!["bobby@z.de"], "an address already in the field is not offered again");
        assert_eq!(complete("a@b.de, bo", "Bob Builder <bob@x.de>"), "a@b.de, Bob Builder <bob@x.de>, ");
        assert_eq!(complete("bo", "Bob <bob@x.de>"), "Bob <bob@x.de>, ");
        assert_eq!(mailbox_text("Müller, Hans", "h@x.de"), "\"Müller, Hans\" <h@x.de>");
        assert_eq!(mailbox_text("", "h@x.de"), "h@x.de");
        assert_eq!(mailbox_text("Ann", "a@x.de"), "Ann <a@x.de>");
    }

    // spec: MAIL-131
    #[test]
    fn a_compose_window_knows_what_is_unsaved_and_whether_there_is_anything_to_lose() {
        let mut c = Compose::new(crate::mail::compose::new_draft("a", "Ada", "ada@example.com", "Ada"));
        assert!(!c.unsaved() && !c.has_content(), "a new mail with only a signature is untouched");
        c.draft.body = "Hello".into();
        c.touch();
        assert!(c.unsaved() && c.has_content());
        c.saved_rev = Some(c.rev);
        assert!(!c.unsaved());
        c.touch();
        assert!(c.unsaved());
        let mut loaded = Compose::from_saved(c.draft.clone(), 5);
        assert!(!loaded.unsaved());
        loaded.touch();
        assert!(loaded.unsaved());
    }
}
