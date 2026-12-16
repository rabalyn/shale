//! The dialogs built into Shale, registered under the addon id `shale` (EXT-047): `shale/calendars`
//! (the calendar settings), `shale/event` (the event dialog), `shale/mail_accounts` and
//! `shale/social` (the feed accounts), and the typed constructors and accessors of their state.

use super::{register, ModalDesc, ModalSource};
use crate::app::dialog_text::DialogText;
use crate::app::{Modal, ShaleApp};
use crate::calendar::dialog::{CalendarDialog, EventDialog};
use crate::dialog::Dialog;
use crate::mail::dialog::MailDialog;
use crate::registry::{Key, Registry};
use crate::social::accounts_ui::SocialDialog;
use eframe::egui::Context;
use std::any::Any;

fn core(name: &str) -> Key {
    Key::core(name).expect("a built-in key is valid")
}

/// The registry with the dialogs built into Shale (the order is the one of the constants of [`ModalSource`]).
pub fn registry() -> Registry<ModalDesc> {
    let mut reg = Registry::new();
    let all = [
        ModalDesc { key: core("calendars"), draw: calendars, secret_input: true, held: |_| DialogText::unwritten("Calendars") },
        ModalDesc { key: core("event"), draw: event, secret_input: false, held: event_held },
        ModalDesc { key: core("mail_accounts"), draw: mail_accounts, secret_input: true, held: |_| DialogText::unwritten("Mail accounts") },
        ModalDesc { key: core("social"), draw: social, secret_input: false, held: |_| DialogText::unwritten("Feed accounts") },
    ];
    for desc in all {
        register(&mut reg, desc).expect("the built-in dialogs do not clash");
    }
    reg
}

/// The event dialog holds what the person changed in its fields; a dialog that is as it opened holds nothing (#1509). A state of another type holds nothing.
fn event_held(state: &dyn Any) -> DialogText {
    match state.downcast_ref::<EventDialog>().and_then(EventDialog::unsaved_text) {
        Some(text) => DialogText::text("Event", text),
        None => DialogText::Nothing,
    }
}

fn calendars(app: &mut ShaleApp, ctx: &Context, state: &mut dyn Any) -> bool {
    let Some(d) = state.downcast_mut::<CalendarDialog>() else { return true };
    let mut keep = true;
    let mut st = (&mut *d, None);
    let calendar = &app.calendar;
    let resp =
        Dialog::new("calendars", "Calendars").width(560.0).show_with_footer(ctx, &mut st, |ui, (d, out)| *out = crate::calendar::dialog::show(ui, d, calendar), |ui, (d, out)| *out = crate::calendar::dialog::footer(ui, d).or(out.take()));
    let out = st.1;
    if let Some(a) = out {
        if app.calendar_dialog_action(d, a) {
            keep = false;
        }
    }
    if resp.should_close() {
        keep = false;
    }
    keep
}

fn mail_accounts(app: &mut ShaleApp, ctx: &Context, state: &mut dyn Any) -> bool {
    let Some(d) = state.downcast_mut::<MailDialog>() else { return true };
    let mut keep = true;
    let mut st = (&mut *d, None);
    let mail = &app.mail;
    let resp = Dialog::new("mail-accounts", "Mail accounts").width(720.0).show_with_footer(ctx, &mut st, |ui, (d, out)| *out = crate::mail::dialog::show(ui, d, mail), |ui, (d, out)| *out = crate::mail::dialog::footer(ui, d).or(out.take()));
    let out = st.1;
    if let Some(a) = out {
        if app.mail_dialog_action(d, a) {
            keep = false;
        }
    }
    if resp.should_close() {
        keep = false;
    }
    // closing the dialog (Done, Cancel, Esc, a click outside) stops its browser sign-ins (JOB-010, JOB-032)
    if !keep {
        app.mail.cancel_sign_ins();
    }
    keep
}

fn social(app: &mut ShaleApp, ctx: &Context, state: &mut dyn Any) -> bool {
    let Some(d) = state.downcast_mut::<SocialDialog>() else { return true };
    let mut keep = true;
    let accounts = app.cfg.social_accounts.clone();
    let check_minutes = app.cfg.social_check_minutes;
    let mut st = (&mut *d, None);
    let resp = Dialog::new("social-accounts", "Feed accounts").width(560.0).show_with_footer(
        ctx,
        &mut st,
        |ui, (d, out)| *out = crate::social::accounts_ui::show(ui, d, &accounts, check_minutes),
        |ui, (d, out)| *out = crate::social::accounts_ui::footer(ui, d).or(out.take()),
    );
    let close_asked = resp.should_close();
    if let Some(a) = st.1 {
        if app.social_dialog_action(a) {
            keep = false;
        }
    }
    // Esc / clicking outside closes it, but not while a sign-in is running
    if close_asked && !d.busy() {
        keep = false;
    }
    keep
}

fn event(app: &mut ShaleApp, ctx: &Context, state: &mut dyn Any) -> bool {
    let Some(d) = state.downcast_mut::<EventDialog>() else { return true };
    let mut keep = true;
    // the people of the address books, asked once when the dialog opens (CAL-048)
    if d.attendees.people.is_none() {
        d.attendees.people = Some(app.event_people());
    }
    let title = if d.original.is_some() { "Edit event" } else { "New event" };
    // the dialog, the calendars, and what the content or the footer ended with
    let mut st = (&mut *d, &mut app.calendar, None);
    let resp = Dialog::new("event", title).width(460.0).show_with_footer(
        ctx,
        &mut st,
        |ui, (d, store, out)| *out = crate::calendar::dialog::show_event(ui, d, store),
        |ui, (d, store, out)| {
            // a finished save closes the dialog: its footer has nothing left to do
            if out.is_none() {
                *out = crate::calendar::dialog::event_footer(ui, d, store);
            }
        },
    );
    let close_asked = resp.should_close();
    match st.2 {
        Some(crate::calendar::dialog::EventResult::Saved(msg)) => {
            app.cal.last_event_calendar = Some(d.calendar.clone());
            app.toast(msg);
            // the new attendees get their person notes (CAL-051)
            if let Some(people) = app.make_event_people(&d.attendees.new_people()) {
                app.toast(people);
            }
            keep = false;
        }
        Some(crate::calendar::dialog::EventResult::Cancel) => keep = false,
        None => {}
    }
    // Esc / clicking outside closes it, but not while a save is still running
    if close_asked && !d.is_saving() {
        keep = false;
    }
    keep
}

impl Modal {
    pub fn calendars(d: CalendarDialog) -> Modal {
        Modal::of_source(ModalSource::CALENDARS, d)
    }

    pub fn event(d: EventDialog) -> Modal {
        Modal::of_source(ModalSource::EVENT, d)
    }

    pub fn mail_accounts(d: MailDialog) -> Modal {
        Modal::of_source(ModalSource::MAIL_ACCOUNTS, d)
    }

    pub fn social(d: SocialDialog) -> Modal {
        Modal::of_source(ModalSource::SOCIAL, d)
    }

    pub fn is_mail_accounts(&self) -> bool {
        self.is_source(ModalSource::MAIL_ACCOUNTS)
    }

    pub fn is_social(&self) -> bool {
        self.is_source(ModalSource::SOCIAL)
    }

    pub fn as_social_mut(&mut self) -> Option<&mut SocialDialog> {
        self.source_state_mut(ModalSource::SOCIAL)
    }

    #[cfg(test)]
    pub fn is_calendars(&self) -> bool {
        self.is_source(ModalSource::CALENDARS)
    }

    #[cfg(test)]
    pub fn as_calendars(&self) -> Option<&CalendarDialog> {
        self.source_state(ModalSource::CALENDARS)
    }

    #[cfg(test)]
    pub fn as_event(&self) -> Option<&EventDialog> {
        self.source_state(ModalSource::EVENT)
    }

    #[cfg(test)]
    pub fn as_event_mut(&mut self) -> Option<&mut EventDialog> {
        self.source_state_mut(ModalSource::EVENT)
    }

    #[cfg(test)]
    pub fn as_mail_accounts(&self) -> Option<&MailDialog> {
        self.source_state(ModalSource::MAIL_ACCOUNTS)
    }

    #[cfg(test)]
    pub fn as_mail_accounts_mut(&mut self) -> Option<&mut MailDialog> {
        self.source_state_mut(ModalSource::MAIL_ACCOUNTS)
    }

    #[cfg(test)]
    pub fn as_social(&self) -> Option<&SocialDialog> {
        self.source_state(ModalSource::SOCIAL)
    }
}
