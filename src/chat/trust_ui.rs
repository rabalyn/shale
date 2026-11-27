//! What the person sees of the trust of an account (CHAT-300 to CHAT-319): the state in Settings → Matrix with its
//! two ways to verify, the banner above a room while the device is not verified, and the dialogs: "Verify this
//! device" (use another device, or enter the recovery key or passphrase), the comparison of the seven pictures, and
//! the masked field of the recovery key. Everything a click asks for goes to the account's source (`ChatState::trust_cmd`).

use super::state::ChatState;
use super::trust::{self, BackupStatus, Dialog, Recover, TrustCmd, Verify};
use super::{ChatAccountEntry, TrustState};
use crate::theme;
use eframe::egui::{self, Rect, RichText, Ui};

/// The one sentence of what the state means for the person.
pub fn explain(trust: TrustState) -> &'static str {
    match trust {
        TrustState::Verified => "This device is verified. It can read your encrypted messages.",
        TrustState::Unverified => "This device is not verified. Until it is, encrypted messages that were sent before it was added cannot be read here.",
        TrustState::NeedsRecoveryKey => "This device is verified, but it lacks the keys of older messages. Enter the recovery key to read them.",
    }
}

/// The state of an account's trust and the ways to improve it, below the account in Settings → Matrix.
pub fn settings(ui: &mut Ui, st: &mut ChatState, entry: &ChatAccountEntry, rects: &mut Vec<(String, Rect)>) {
    let Some(a) = st.account(&entry.id) else { return };
    let (trust, backup, busy, devices) = (a.info.trust, a.info.backup, a.trust.recover.busy(), a.trust.devices.clone());
    let pal = theme::palette();
    ui.horizontal_wrapped(|ui| {
        let (mark, colour) = if trust == TrustState::Verified { ("✓", pal.ok_text) } else { ("!", pal.warn) };
        ui.label(RichText::new(mark).strong().color(colour));
        ui.label(RichText::new(explain(trust)).color(colour));
    });
    theme::hint(ui, backup.label());
    if busy || backup == BackupStatus::Restoring {
        ui.horizontal(|ui| {
            ui.spinner();
            theme::hint(ui, trust::recover_text(&st.account(&entry.id).map(|a| a.trust.recover.clone()).unwrap_or_default()).unwrap_or_else(|| "Restoring…".into()));
        });
    }
    let mut ask = None;
    ui.horizontal_wrapped(|ui| {
        if trust == TrustState::Unverified {
            let r = ui.button("Verify this device…");
            rects.push((format!("verify:{}", entry.id), r.rect));
            if r.clicked() {
                ask = Some(Dialog::Choose);
            }
        }
        if trust != TrustState::Verified || backup != BackupStatus::On {
            let r = ui.button("Enter recovery key…");
            rects.push((format!("recovery:{}", entry.id), r.rect));
            if r.clicked() {
                ask = Some(Dialog::Recovery);
            }
        }
    });
    if let Some(d) = ask {
        st.open_trust_dialog(&entry.id, d);
    }
    let id = entry.id.clone();
    egui::CollapsingHeader::new("Your devices").default_open(true).show(ui, |ui| {
        if devices.is_empty() {
            theme::hint(ui, "Not loaded yet.");
        }
        for d in &devices {
            ui.horizontal(|ui| {
                ui.label(format!("{}{}", d.label(), if d.this { " (this device)" } else { "" }));
                theme::hint(ui, if d.verified { "verified" } else { "not verified" });
            });
        }
        let r = ui.small_button("Refresh");
        rects.push((format!("devices-refresh:{id}"), r.rect));
        if r.clicked() {
            st.trust_cmd(&id, TrustCmd::ListDevices);
        }
    });
}

/// The banner above a room while the account's device is not verified (CHAT-301): what it means and the ways out.
pub fn banner(ui: &mut Ui, st: &mut ChatState, account: &str) {
    let Some(a) = st.account(account) else { return };
    let (trust, problem) = (a.info.trust, a.problem.is_some());
    if trust == TrustState::Verified || problem {
        return;
    }
    let pal = theme::palette();
    let mut ask = None;
    egui::Frame::new().fill(pal.warn_bg).inner_margin(egui::Margin::symmetric(8, 6)).corner_radius(4).show(ui, |ui| {
        ui.add(egui::Label::new(RichText::new(explain(trust)).color(pal.warn)).wrap());
        ui.horizontal_wrapped(|ui| {
            if trust == TrustState::Unverified {
                let r = ui.button("Verify this device…");
                st.rects.push(("banner-verify".into(), r.rect));
                if r.clicked() {
                    ask = Some(Dialog::Choose);
                }
            }
            let r = ui.button("Enter recovery key…");
            st.rects.push(("banner-recovery".into(), r.rect));
            if r.clicked() {
                ask = Some(Dialog::Recovery);
            }
        });
    });
    ui.add_space(4.0);
    if let Some(d) = ask {
        st.open_trust_dialog(account, d);
    }
}

/// The dialogs of every account, once a frame (the app calls it; an incoming request of another device shows up in
/// whatever the person is looking at, CHAT-303).
pub fn dialogs(ctx: &egui::Context, st: &mut ChatState) {
    let ids: Vec<String> = st.accounts.iter().filter(|a| a.trust.verify.active() || a.trust.dialog != Dialog::None).map(|a| a.entry.id.clone()).collect();
    for id in ids {
        let Some(a) = st.account(&id) else { continue };
        let who = a.entry.user_id.clone();
        let (verify, dialog) = (a.trust.verify.clone(), a.trust.dialog);
        let mut rects = vec![];
        if verify.active() {
            verification(ctx, st, &id, &who, &verify, &mut rects);
        } else if dialog == Dialog::Choose {
            choose(ctx, st, &id, &who, &mut rects);
        } else if dialog == Dialog::Recovery {
            recovery(ctx, st, &id, &who, &mut rects);
        }
        st.rects.extend(rects);
    }
}

fn window<'a>(title: &str, id: &str, kind: &'static str) -> egui::Window<'a> {
    egui::Window::new(title.to_string()).id(egui::Id::unique(("chat-trust", kind, id.to_string()))).order(egui::Order::Foreground).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
}

fn choose(ctx: &egui::Context, st: &mut ChatState, id: &str, who: &str, rects: &mut Vec<(String, Rect)>) {
    let mut act = None;
    window("Verify this device", id, "choose").show(ctx, |ui| {
        ui.set_max_width(460.0);
        theme::hint(ui, who.to_string());
        ui.add(egui::Label::new("Verifying proves that this is your device. Then it can read your encrypted messages, including the older ones, and your other devices trust it.").wrap());
        ui.add_space(6.0);
        let other = ui.button("Use another device");
        rects.push(("verify-other".into(), other.rect));
        theme::hint(ui, "Another device that is signed in to this account shows a request; you compare seven pictures.");
        ui.add_space(4.0);
        let key = ui.button("Enter recovery key or passphrase");
        rects.push(("verify-key".into(), key.rect));
        theme::hint(ui, "The key or passphrase you saved when you set up the key backup of this account.");
        ui.add_space(6.0);
        let cancel = ui.button("Cancel");
        rects.push(("verify-cancel".into(), cancel.rect));
        if other.clicked() {
            act = Some(Choice::Other);
        } else if key.clicked() {
            act = Some(Choice::Key);
        } else if cancel.clicked() {
            act = Some(Choice::Cancel);
        }
    });
    match act {
        Some(Choice::Other) => st.trust_cmd(id, TrustCmd::Request { device: None }),
        Some(Choice::Key) => st.open_trust_dialog(id, Dialog::Recovery),
        Some(Choice::Cancel) => {
            if let Some(a) = st.account_trust_mut(id) {
                a.close();
            }
        }
        None => {}
    }
}

enum Choice {
    Other,
    Key,
    Cancel,
}

fn verification(ctx: &egui::Context, st: &mut ChatState, id: &str, who: &str, v: &Verify, rects: &mut Vec<(String, Rect)>) {
    let mut cmd = None;
    let mut close = false;
    window("Verify with another device", id, "verify").show(ctx, |ui| {
        ui.set_max_width(460.0);
        theme::hint(ui, who.to_string());
        ui.add(egui::Label::new(trust::verify_text(v)).wrap());
        if let Verify::Emoji { emoji, .. } = v {
            ui.add_space(6.0);
            egui::Grid::new(("chat-trust-emoji", id.to_string())).num_columns(7).spacing([14.0, 2.0]).show(ui, |ui| {
                for e in emoji {
                    ui.label(RichText::new(&e.symbol).size(30.0));
                }
                ui.end_row();
                for e in emoji {
                    ui.label(RichText::new(&e.name).size(12.0).color(theme::palette().muted));
                }
                ui.end_row();
            });
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let mut button = |ui: &mut Ui, name: &str, label: &str| -> bool {
                let r = ui.button(label);
                rects.push((name.to_string(), r.rect));
                r.clicked()
            };
            match v {
                Verify::Incoming { .. } => {
                    if button(ui, "verify-accept", "Accept") {
                        cmd = Some(TrustCmd::Accept);
                    }
                    if button(ui, "verify-decline", "Decline") {
                        cmd = Some(TrustCmd::Cancel);
                    }
                }
                Verify::Emoji { .. } => {
                    if button(ui, "verify-match", "They match") {
                        cmd = Some(TrustCmd::Confirm);
                    }
                    if button(ui, "verify-mismatch", "They do not match") {
                        cmd = Some(TrustCmd::Mismatch);
                    }
                }
                Verify::Waiting { .. } | Verify::Confirmed => {
                    if button(ui, "verify-stop", "Cancel") {
                        cmd = Some(TrustCmd::Cancel);
                    }
                }
                Verify::Done | Verify::Cancelled { .. } => {
                    if button(ui, "verify-close", "Close") {
                        close = true;
                    }
                }
                Verify::Idle => {}
            }
        });
    });
    if let Some(c) = cmd {
        st.trust_cmd(id, c);
    }
    if close {
        if let Some(a) = st.account_trust_mut(id) {
            a.close();
        }
    }
}

fn recovery(ctx: &egui::Context, st: &mut ChatState, id: &str, who: &str, rects: &mut Vec<(String, Rect)>) {
    let field = egui::Id::unique(("chat-trust-key", id.to_string()));
    let (mut send, mut cancel) = (false, false);
    let Some(recover) = st.account(id).map(|a| a.trust.recover.clone()) else { return };
    let Some(trust) = st.account_trust_mut(id) else { return };
    window("Enter recovery key or passphrase", id, "recovery").show(ctx, |ui| {
        ui.set_max_width(460.0);
        theme::hint(ui, who.to_string());
        ui.add(egui::Label::new("The recovery key (a row of letters and numbers in groups of four) or the passphrase unlocks the key backup of this account. Shale does not keep it: it is used once to unlock the keys and then forgotten.").wrap());
        ui.add_space(6.0);
        let busy = recover.busy();
        let edit = ui.add_enabled(!busy, egui::TextEdit::singleline(&mut *trust.typed).id(field).password(true).desired_width(360.0).hint_text("recovery key or passphrase"));
        rects.push(("recovery-field".into(), edit.rect));
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if let Some(text) = trust::recover_text(&recover) {
            if matches!(recover, Recover::Failed(_)) {
                theme::problem(ui, text);
            } else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    theme::hint(ui, text);
                });
            }
        }
        ui.horizontal(|ui| {
            let go = ui.add_enabled(!busy && !trust.typed.trim().is_empty(), egui::Button::new("Recover"));
            rects.push(("recovery-go".into(), go.rect));
            let stop = ui.button(if busy { "Close" } else { "Cancel" });
            rects.push(("recovery-cancel".into(), stop.rect));
            send = go.clicked() || (enter && !busy && !trust.typed.trim().is_empty());
            cancel = stop.clicked();
        });
    });
    if send {
        if let Some(secret) = trust.take_secret() {
            // the text edit keeps a copy in its undo history: the state of the field goes with it
            ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(field));
            st.trust_cmd(id, TrustCmd::Recover(secret));
        }
    } else if cancel {
        trust.close();
        ctx.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(field));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-301
    #[test]
    fn each_state_is_explained_in_a_sentence_of_its_own() {
        let all = [TrustState::Verified, TrustState::Unverified, TrustState::NeedsRecoveryKey];
        let texts: Vec<&str> = all.iter().map(|t| explain(*t)).collect();
        assert!(texts[0].contains("can read your encrypted messages") && texts[1].contains("not verified") && texts[2].contains("recovery key"));
        let mut unique = texts.clone();
        unique.dedup();
        assert_eq!(unique.len(), 3);
    }
}
