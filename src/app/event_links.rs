//! A click on a link to a calendar event, `shale://event/…` (CAL-056, #1726): the calendar of the right sidebar, or without one the
//! calendar tab, goes to the event in the view it has and opens its card. The keyboard focus is not taken. A link of a calendar
//! that still loads waits for it, unless the person moved on.

use super::{RightPanel, ShaleApp, View};
use crate::calendar::store::Occ;
use crate::calendar::ui::{CalendarView, PendingLink};
use crate::i18n::tr;
use crate::templates::event;
use crate::time as t;

impl ShaleApp {
    /// Follow the address of a link: an event of the calendar in Shale, anything else in the browser.
    pub(crate) fn open_address(&mut self, address: &str) {
        match crate::event_link::parse(address) {
            Some(target) => self.open_event_link(target),
            None => crate::opener::open_url(address).unwrap_or_else(|e| self.toast(e)),
        }
    }

    fn open_event_link(&mut self, target: crate::event_link::Target) {
        let day = target.date.map(|(y, m, d)| t::days_from_civil(y, m, d));
        let note_day = day.or_else(|| self.note_day_of(&target.uid));
        self.cal.link = Some(PendingLink { uid: target.uid, day, note_day, from: self.link_place() });
        self.event_link_step();
    }

    /// The day the open note knows of the event `uid`: of its `event:` key, else of what it took from the event (TPL-083, TPL-086).
    fn note_day_of(&self, uid: &str) -> Option<i64> {
        let View::Note(rel) = &self.tabbar.tabs.get(self.tabbar.active)?.view else { return None };
        let text = &self.notes.get(rel)?.text;
        let (own, day) = crate::calendar::meeting::split_key(&event::key_of(text)?);
        if own != uid {
            return None;
        }
        day.or_else(|| {
            let entry = event::read_snapshot(text).entries.into_iter().find(|e| e.field == "date" || e.field.starts_with("start"))?;
            let (y, m, d) = crate::event_link::parse_date(entry.value.get(..10)?)?;
            Some(t::days_from_civil(y, m, d))
        })
    }

    /// What the person looks at: a link that waits is given up when this changes.
    fn link_place(&self) -> (u64, i64, i64) {
        (self.tabbar.tabs.get(self.tabbar.active).map_or(0, |tab| tab.id), self.cal.side.anchor, self.cal.main.anchor)
    }

    fn event_link_step(&mut self) {
        let Some(link) = self.cal.link.take() else { return };
        let found: Option<Occ> = self.calendar.occurrence_of(&link.uid, link.day);
        if let Some(occ) = found {
            return self.calendar_for_link().jump_to(occ);
        }
        if self.calendar.is_loading() {
            if link.from == self.link_place() {
                self.cal.link = Some(link);
            }
            return;
        }
        if let Some(day) = link.note_day {
            self.calendar_for_link().show_day(day);
        }
        self.toast(tr("calendar-link-missing"));
    }

    /// The calendar a link shows its event in, brought to the front: the sidebar's, else the calendar tab.
    fn calendar_for_link(&mut self) -> &mut CalendarView {
        if self.side.layout.show_panel(RightPanel::CALENDAR) {
            self.cfg.show_right = true;
            &mut self.cal.side
        } else {
            self.show_view(View::calendar(), false);
            &mut self.cal.main
        }
    }

    /// Every frame: the link that waits for its calendar, and the words for the tooltip of a link the pointer is on.
    pub(crate) fn event_links_tick(&mut self, ctx: &eframe::egui::Context) {
        self.event_link_step();
        let Some(address) = crate::event_link::hovered(ctx) else { return };
        let words = self.event_link_words(&address).unwrap_or_else(|| address.clone());
        crate::event_link::say(ctx, &address, words);
    }

    /// Title and time of the event of `address`, when the calendar has it.
    pub(crate) fn event_link_words(&self, address: &str) -> Option<String> {
        let target = crate::event_link::parse(address)?;
        let day = target.date.map(|(y, m, d)| t::days_from_civil(y, m, d));
        let occ = self.calendar.occurrence_of(&target.uid, day)?;
        let title = &self.calendar.event(&occ)?.summary;
        let title = if title.is_empty() { tr("tpl-event-fallback-title") } else { title.clone() };
        Some(format!("{title}\n{}", crate::calendar::ui::when_text(&occ)))
    }
}
