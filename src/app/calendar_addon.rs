//! The calendar's side of the window that is not the calendar's own (EXT-195, EXT-194): the way to the add-ons whose calendars the store holds
//! (`HostLink`, in `calendar_link.rs`), the logins the calendars are reached with, and the entry that opens the event editor on an event to prefill
//! with a calendar chosen (`open_new_event`, for the share of a note as a calendar event, #1214).

use super::ShaleApp;
use std::collections::HashMap;

impl ShaleApp {
    /// The calendar a new event goes to: `hint` (the id or the name of a calendar, such as the last one used in the vault) when it is a calendar that can be
    /// written, else the calendar used for the last new event, else the first that is shown, else the first. None: no calendar yet.
    pub(crate) fn event_calendar(&self, hint: Option<&str>) -> Option<String> {
        let srcs = &self.calendar.sources;
        let hinted = hint.and_then(|h| srcs.iter().find(|s| (s.id == h || s.name.eq_ignore_ascii_case(h)) && s.enabled && !self.calendar.read_only.contains(&s.id)));
        let last = self.cal.last_event_calendar.as_ref().and_then(|id| srcs.iter().find(|s| s.id == *id));
        hinted.or(last).or_else(|| srcs.iter().find(|s| s.enabled)).or_else(|| srcs.first()).map(|s| s.id.clone())
    }

    /// Opens the event editor on a new event that starts out as `prefill`, in the calendar `calendar_hint` names when it can be written (EXT-195, #1214). It uses
    /// only the calendar list of the store, so it works while the add-on of a calendar is off: saving then says why it cannot. False: there is no calendar, and the
    /// calendar settings are opened instead.
    #[cfg(test)] // until the share of a note as a calendar event (#1214) calls it
    pub(crate) fn open_new_event(&mut self, prefill: &crate::calendar::ics::Event, calendar_hint: Option<&str>) -> bool {
        let Some(id) = self.event_calendar(calendar_hint) else {
            self.open_calendar_settings();
            return false;
        };
        let mut d = crate::calendar::dialog::EventDialog::new_from(id, prefill);
        d.week_monday = self.cfg.calendar.week_starts_monday;
        self.modal = Some(super::Modal::event(d));
        true
    }

    /// The dialog of the calendar settings is left for the page of an add-on: what it holds is kept as if Done was pressed, so nothing the person did there is lost.
    pub(crate) fn keep_calendar_dialog(&mut self, d: &crate::calendar::dialog::CalendarDialog) {
        self.cfg.calendars = d.sources.clone();
        self.cfg.calendar.week_starts_monday = d.week_monday;
        self.calendar.set_sources(self.cfg.calendars.clone());
        self.save_config();
    }

    /// Every frame: the login (server and user name) of each calendar of an add-on goes to the store, for the own addresses of the person (CAL-047).
    pub(crate) fn calendar_logins_tick(&mut self) {
        let mut logins: HashMap<String, (String, String)> = HashMap::new();
        for s in &self.cfg.calendars {
            if let crate::calendar::store::SourceKind::Addon { addon, account, .. } = &s.kind {
                let found = crate::extension::accounts::model::read(&self.cfg.addons, addon).into_iter().find(|a| a.id == *account);
                if let Some(login) = found.and_then(|a| crate::extension::accounts::logins::login_of(&a, &self.cfg.logins).cloned()) {
                    logins.insert(s.id.clone(), (login.base(), login.user.clone()));
                }
            }
        }
        self.calendar.set_addon_logins(logins);
    }
}
