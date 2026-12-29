//! What the box shows of the files it will send (CHAT-524, CHAT-525, CHAT-526, #847): the chips under the field, one for each
//! `[[link]]` of the text, and the dialog that asks about **each** file, one after the other.
//!
//! The dialog is the gate of a file: it names the room, whether it is encrypted, how many people will receive the file, the
//! file (its path in the vault) and its size, and what the personal-data check found; **Cancel has the focus**, so Enter
//! cancels; nothing is remembered, so the next file, and the same file again, ask again.

use super::attach::{size_words, Link, Prepared};
use crate::chat::composer::BoxRef;
use crate::chat::state::files::Stage;
use crate::chat::state::ChatState;
use crate::chat::Encryption;
use crate::personal_data::Finding;
use crate::theme;
use eframe::egui::{self, Rect, RichText, Ui};

/// The most findings the dialog lists (the rest is counted).
const SHOWN_FINDINGS: usize = 8;

/// A finding in words for the person: the ones that are about the whole check and no file (the list of contacts is cut at its limit, or notes of it cannot
/// be read, SITE-100) have no file to name.
fn finding_words(f: &Finding) -> String {
    if f.path != crate::personal_data::VAULT_WIDE {
        return f.words();
    }
    if f.id == crate::personal_data::UNREAD_CONTACTS_ID {
        // the preview names the notes already: "1 contact note cannot be read (People/Anna.md): its names and addresses were not looked for"
        return format!("{}.", f.preview);
    }
    "The list of your contacts is too long to be checked to the end, so the names and addresses of some of them were not looked for.".to_string()
}

/// A line of the dialog, remembered by name for the tests.
fn put(ui: &mut Ui, named: &mut Vec<(String, Rect)>, name: &str, text: RichText) {
    let l = ui.label(text);
    named.push((name.into(), l.rect));
}

/// The chips of a box (CHAT-524), of its own text only; a box that takes no file shows none (#1299): a file that will go after the text, with its name, kind and size and a cross to
/// take it out, and a link that cannot be a file, in red, with the reason (it goes as the plain text of its name).
pub fn chips(ui: &mut Ui, st: &mut ChatState, b: &BoxRef, rects: &mut Vec<(String, Rect)>) {
    let pal = theme::palette();
    let items: Vec<(usize, Link)> = st.composer.links(b).iter().enumerate().map(|(i, r)| (i, r.link.clone())).collect();
    let mut remove = None;
    for (i, link) in items {
        ui.horizontal_wrapped(|ui| match &link {
            Link::Attach(c) => {
                let l = ui.label(RichText::new(format!("📎 {} · {} · {}", c.name, c.kind(), size_words(c.size))).size(12.5));
                rects.push((format!("attach-chip:{i}"), l.rect));
                let x = crate::clickable::pointer(ui.small_button("✕")).on_hover_text("Do not attach this file (its link leaves the text)");
                rects.push((format!("attach-chip-remove:{i}"), x.rect));
                if x.clicked() {
                    remove = Some(i);
                }
                ui.label(RichText::new("is sent as its own message after the text, once you confirm it").size(12.0).color(pal.faint));
                if c.links_out > 0 {
                    let n = c.links_out;
                    let text = format!("It links to {n} other {}; they are not sent.", if n == 1 { "file" } else { "files" });
                    let m = ui.label(RichText::new(text).size(12.0).color(pal.warn));
                    rects.push((format!("attach-chip-links:{i}"), m.rect));
                }
            }
            Link::Refused { target, why } => {
                let l = ui.label(RichText::new(format!("[[{target}]]: {why}")).size(12.5).color(pal.link_missing));
                rects.push((format!("attach-chip-refused:{i}"), l.rect));
            }
        });
    }
    if let Some(i) = remove {
        st.composer.remove_link(b, i);
    }
}

/// What the check of a file that is ready found (CHAT-526): whether it was checked, what it holds of the person's, whether it was opened, and the findings.
fn ready_lines(ui: &mut Ui, named: &mut Vec<(String, Rect)>, p: &Prepared, kind: &str, opened: bool) {
    let pal = theme::palette();
    if !p.scanned {
        put(ui, named, "file-unscanned", RichText::new(format!("Not checked for personal data (a {kind})")).color(pal.muted));
    } else if p.findings.is_empty() {
        put(ui, named, "file-scanned", RichText::new("Checked for personal data: nothing found.").color(pal.muted));
    }
    // the comments and own versions that the bytes hold go along with the file: said, never what they say (#1482); a warning, it blocks nothing
    if let Some(words) = p.private.words() {
        put(ui, named, "file-private", RichText::new(words).color(pal.warn));
    }
    if opened {
        put(ui, named, "file-looked", RichText::new("You opened it, and it was looked at again. Send it only if everyone in the room may have it.").color(pal.muted));
    }
    if let Some(why) = &p.guarded {
        put(ui, named, "file-guarded", RichText::new(format!("Check it yourself first: {why}.")).strong().color(pal.warn));
    }
    for (i, f) in p.findings.iter().take(SHOWN_FINDINGS).enumerate() {
        put(ui, named, &format!("file-finding:{i}"), RichText::new(format!("• {}", finding_words(f))).size(12.5).color(pal.warn));
    }
    if p.findings.len() > SHOWN_FINDINGS {
        ui.label(RichText::new(format!("… and {} more.", p.findings.len() - SHOWN_FINDINGS)).size(12.5).color(pal.warn));
    }
}

/// The dialog of the file that is first in line (CHAT-525, CHAT-526), drawn every frame by the window. Returns the vault path
/// of a note that the person asked to open (it opens in a tab; the dialog waits and asks again when it has been looked at).
pub fn dialog(ctx: &egui::Context, st: &mut ChatState) -> Option<String> {
    let pal = theme::palette();
    let (chat, cand, stage, opened, notice, front_id) = {
        let p = st.files.front()?;
        (p.chat.clone(), p.cand.clone(), p.stage.clone(), p.opened, p.notice.clone(), st.files.front_id())
    };
    let limit = st.files.limit_of_front();
    let blocked = st.files.front().and_then(|p| p.blocked(limit));
    let (room, account, members, encryption) = match st.account(&chat.account) {
        Some(a) => {
            let r = a.rooms.get(&chat.room);
            (r.map_or(chat.room.clone(), |r| r.name.clone()), a.entry.user_id.clone(), r.map_or(0, |r| r.members), r.map_or(Encryption::Unknown, |r| r.encryption))
        }
        None => (chat.room.clone(), chat.account.clone(), 0, Encryption::Unknown),
    };
    let needs_check = matches!(&stage, Stage::Ready(p) if p.needs_check());
    let (mut confirm, mut cancel, mut open) = (false, false, false);
    let mut named: Vec<(String, Rect)> = vec![];
    egui::Window::new("Send a file?").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
        ui.set_max_width(480.0);
        put(ui, &mut named, "file-room", RichText::new(format!("To ‹{room}› ({account})")).strong());
        let reach = if members == 0 { "the members of the room".to_string() } else { format!("{members} {}", if members == 1 { "member" } else { "members" }) };
        put(ui, &mut named, "file-members", RichText::new(format!("{reach} will receive it.")));
        match encryption {
            Encryption::Encrypted => put(ui, &mut named, "file-encryption", RichText::new("Encrypted: only the room's devices can read it").color(pal.muted)),
            Encryption::Plain => put(ui, &mut named, "file-encryption", RichText::new("NOT encrypted: the server and its administrators can read it").strong().color(pal.warn)),
            Encryption::Unknown => put(ui, &mut named, "file-encryption", RichText::new("Whether the room is encrypted is not known yet.").color(pal.warn)),
        }
        ui.add_space(4.0);
        put(ui, &mut named, "file-path", RichText::new(format!("File: {}", cand.rel)));
        let size = match &stage {
            Stage::Ready(p) => p.size,
            _ => cand.size,
        };
        let allowed = limit.map_or(String::new(), |m| format!(" (at most {} can be sent)", size_words(crate::chat::composer::attach::effective_cap(m))));
        put(ui, &mut named, "file-size", RichText::new(format!("Size: {}{allowed}", size_words(size))));
        if cand.links_out > 0 {
            let n = cand.links_out;
            put(ui, &mut named, "file-links", RichText::new(format!("It links to {n} other {}; they are not sent.", if n == 1 { "file" } else { "files" })).color(pal.muted));
        }
        ui.add_space(4.0);
        if let Some(n) = &notice {
            put(ui, &mut named, "file-notice", RichText::new(n.as_str()).color(pal.warn));
        }
        match &stage {
            Stage::Checking => {
                ui.horizontal(|ui| {
                    ui.add(crate::spinner::Spinner::new());
                    put(ui, &mut named, "file-checking", RichText::new(format!("Checking {}…", cand.name)).color(pal.muted));
                });
            }
            Stage::Unsendable(why) => put(ui, &mut named, "file-unsendable", RichText::new(why.as_str()).color(pal.warn)),
            Stage::Ready(p) => ready_lines(ui, &mut named, p, cand.kind(), opened),
        }
        ui.add_space(6.0);
        if let Some(why) = blocked.as_ref().filter(|_| !matches!(stage, Stage::Checking | Stage::Unsendable(_))) {
            put(ui, &mut named, "file-blocked", RichText::new(why.as_str()).size(12.5).color(pal.faint));
        }
        ui.horizontal(|ui| {
            if needs_check {
                let o = ui.button(if cand.note { "Open the note" } else { "Open the file" });
                named.push(("file-open".into(), o.rect));
                open = o.clicked();
            }
            let label = if needs_check { "Send anyway (I checked)" } else { "Send file" };
            let b = ui.add_enabled(blocked.is_none(), egui::Button::new(label));
            named.push(("file-confirm".into(), b.rect));
            confirm = b.clicked();
            let c = ui.button("Cancel");
            named.push(("file-cancel".into(), c.rect));
            cancel = c.clicked();
            // Cancel has the focus when the dialog of a file opens, so Enter answers no (CHAT-525); the other buttons are
            // reached with Tab
            let key = egui::Id::unique(("chat-file-dialog", front_id));
            if !ctx.data(|d| d.get_temp::<bool>(key)).unwrap_or(false) {
                c.request_focus();
                ctx.data_mut(|d| d.insert_temp(key, true));
            }
        });
    });
    st.rects.extend(named);
    if cancel {
        st.files.cancel_front();
        return None;
    }
    if confirm {
        st.confirm_file();
        return None;
    }
    if open {
        let now = st.clock;
        return st.files.open_front(now);
    }
    None
}
