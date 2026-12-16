//! The notice of a post that an earlier run kept (SOC-085, #1459): it does not open a box over the person's work. It says that an unsent post was
//! kept and offers "Continue writing" and "Discard", and it stays, over any number of starts, until one is chosen. A post whose account is gone or
//! changed is not put into a box by itself: its text can be copied. The state is in `draft_keep.rs`; the window acts on the answer.

use super::draft_keep::{Kept, Status, Why};
use super::state::SocialState;
use super::SocialAccountEntry;
use crate::theme;
use eframe::egui::{self, CornerRadius, Pos2, Stroke};

/// What the person chose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Continue,
    Discard,
}

/// What the notice says first. A post of an earlier run was kept when Shale closed; a parked box (#1511) was kept because its account dropped out of the settings or its
/// tab was closed, and the words say which. "May be out already" is said in both.
pub(super) fn head(kept: &Kept, status: &Status) -> String {
    let out = " It may be out already: look at your feed before you send it again.";
    let lead = match (&kept.parked, status) {
        (None, _) if kept.saved.maybe_out => return format!("A post was being sent when Shale closed.{out}"),
        (None, _) => return "A post you were writing was kept. It has not been sent.".to_string(),
        (Some(p), Status::TextOnly(_)) if p.why == Why::Account => "The account of the post you were writing is not in Shale's settings any more.",
        (Some(p), _) if p.why == Why::Account => "The post you were writing was kept because its account was not in Shale's settings.",
        (Some(_), _) => "The tab of the post you were writing was closed.",
    };
    if kept.saved.maybe_out {
        format!("{lead} The post is kept.{out}")
    } else {
        format!("{lead} The post is kept and has not been sent.")
    }
}

/// Show the notice while a kept post waits. Every control puts its place into `rects` under `kept-post:…` (tests click them there).
pub fn notice(ctx: &egui::Context, st: &mut SocialState, accounts: &[SocialAccountEntry]) -> Option<Act> {
    let kept = st.kept.as_ref()?;
    let status = kept.status(accounts);
    let head = head(kept, &status);
    let (what, text) = (kept.describe(), kept.saved.plain_text());
    st.rects.retain(|r| !r.0.starts_with("kept-post:"));
    let screen = ctx.content_rect();
    let (mut act, mut copied, mut rects) = (None, false, vec![]);
    egui::Area::new(egui::Id::new("kept-post-notice")).order(egui::Order::Tooltip).fixed_pos(Pos2::new(screen.min.x + 60.0, screen.max.y - 270.0)).show(ctx, |ui| {
        egui::Frame::new().fill(theme::palette().banner_notice_bg).stroke(Stroke::new(1.0, theme::palette().accent.gamma_multiply(0.6))).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_max_width(420.0);
            let r = ui.add(egui::Label::new(egui::RichText::new(&head).color(theme::palette().text)).wrap());
            rects.push(("kept-post:text".to_string(), r.rect));
            ui.add(egui::Label::new(egui::RichText::new(&what).color(theme::palette().muted)).wrap());
            if let Status::TextOnly(why) = &status {
                ui.add(egui::Label::new(egui::RichText::new(why).color(theme::palette().text)).wrap());
            }
            ui.horizontal(|ui| {
                match &status {
                    Status::Ready => {
                        let r = ui.button("Continue writing");
                        rects.push(("kept-post:continue".to_string(), r.rect));
                        if r.clicked() {
                            act = Some(Act::Continue);
                        }
                    }
                    Status::TextOnly(_) => {
                        let r = ui.button("Copy the text");
                        rects.push(("kept-post:copy".to_string(), r.rect));
                        if r.clicked() {
                            ui.ctx().copy_text(text.clone());
                            copied = true;
                        }
                    }
                }
                let r = ui.button("Discard");
                rects.push(("kept-post:discard".to_string(), r.rect));
                if r.clicked() {
                    act = Some(Act::Discard);
                }
            });
        });
    });
    st.rects.extend(rects);
    if copied {
        st.messages.push("The text of the post is copied".into());
    }
    act
}
