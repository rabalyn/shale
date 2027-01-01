//! The calendar panel: month, week and day views in three sizes, and an event details popup.

mod dragging;

use crate::calendar::drag::{self, Grid, Kind};
use crate::calendar::store::{CalendarStore, Occ, Scope};
use crate::theme;
use crate::time::{self as t, civil_from_days, days_from_civil, MONTHS, WEEKDAYS};
use eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Month,
    Week,
    Day,
}

impl Mode {
    /// The name the mode is saved under (NAV-046).
    pub fn name(self) -> &'static str {
        match self {
            Mode::Month => "month",
            Mode::Week => "week",
            Mode::Day => "day",
        }
    }

    pub fn from_name(s: &str) -> Option<Mode> {
        [Mode::Month, Mode::Week, Mode::Day].into_iter().find(|m| m.name() == s)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Small,
    Medium,
    Large,
}

pub struct Popup {
    pub occ: Occ,
    pub pos: Pos2,
    opened_frame: u64,
    /// a delete button was clicked and the popup asks "Delete?" (CAL-011): None, or what goes
    confirm: Option<Confirm>,
}

/// What a delete confirmation is about.
#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    /// the event (all its repeats)
    All,
    /// one date of a repeating event
    One,
}

pub enum CalAction {
    Settings,
    OpenLarge,
    /// open the event dialog for a new event starting at this time (UTC seconds)
    NewEventAt(i64),
    /// open the event dialog for this event
    Edit(Occ),
    /// remove this event (a repeating one with all its repeats) from its calendar
    Delete(Occ),
    /// open the event dialog for this one date of a repeating event (CAL-007)
    EditOne(Occ),
    /// remove this one date of a repeating event (CAL-007)
    DeleteOne(Occ),
    /// open the event's link (checked before it is opened)
    OpenUrl(String),
    /// import this event, or this one date of a repeating event, as a note (CAL-034)
    Import(Occ),
    /// the occurrence was dragged to `start` .. `end` (UTC; all-day: days × 86 400); a repeating event: for this date or all repeats (CAL-036 to CAL-038)
    Reschedule {
        occ: Occ,
        start: i64,
        end: i64,
        scope: Scope,
    },
    /// undo the last move or resize (CAL-040)
    Undo,
    /// open the note that was made from the event (CAL-046)
    OpenNote(std::path::PathBuf),
    /// tell the person something (a drag that cannot be done and why, CAL-039)
    Notice(String),
}

/// The first day of the week that holds `day`.
pub(crate) fn week_start_of(day: i64, monday: bool) -> i64 {
    let off = if monday { t::weekday(day) as i64 } else { (t::weekday(day) as i64 + 1) % 7 };
    day - off
}

/// Round a time up to the next full or half hour (local clock); a time already on one stays.
pub fn next_half_hour(utc: i64) -> i64 {
    let (day, secs) = t::utc_to_local(utc);
    let up = (secs + 1799) / 1800 * 1800;
    t::local_to_utc(day + up / 86_400, up % 86_400)
}

/// A new event on `day` starts at the next full or half hour of the current time of day.
pub fn new_event_start(day: i64) -> i64 {
    let (_, secs) = t::utc_to_local(t::now());
    next_half_hour(t::local_to_utc(day, secs))
}

/// An event being dragged out of the calendar (to import it as a note).
#[derive(Clone, Debug)]
pub struct CalDrag {
    /// the event, with the dragged occurrence's start and end
    pub event: crate::calendar::ics::Event,
    pub calendar: String,
}

impl CalDrag {
    pub(crate) fn new(store: &CalendarStore, o: &Occ) -> Option<Self> {
        let mut event = store.event(o)?.clone();
        if event.rrule.is_some() && event.recurrence_id.is_none() {
            // one date of a repeating event
            event.recurrence_id = Some(o.start);
        }
        event.start = o.start;
        event.end = o.end;
        event.href = None;
        event.etag = None;
        Some(CalDrag { event, calendar: store.sources.get(o.source).map(|s| s.name.clone()).unwrap_or_default() })
    }
}

/// The calendar state of the window: the small view of the sidebar, the main view, the deletes
/// started from the event popup, and the calendar new events go to by default.
pub struct CalendarUi {
    pub side: CalendarView,
    pub main: CalendarView,
    /// deletes started from the event popup: (job, calendar)
    pub jobs: Vec<(crate::calendar::store::Job, String)>,
    /// the calendar the last event was saved to (the default for the next new one)
    pub last_event_calendar: Option<String>,
    /// an event link that waits for its calendar (CAL-056)
    pub link: Option<PendingLink>,
}

/// An event link that was followed and whose event is not there yet.
pub struct PendingLink {
    pub uid: String,
    /// the date of the address
    pub day: Option<i64>,
    /// the date of the address, else what the note knows of the event
    pub note_day: Option<i64>,
    /// what the person looked at when they followed it: the tab and the days of the two calendar views
    pub from: (u64, i64, i64),
}

impl CalendarUi {
    pub fn new() -> Self {
        Self { side: CalendarView::new(Size::Small), main: CalendarView::new(Size::Medium), jobs: vec![], last_event_calendar: None, link: None }
    }
}

pub struct CalendarView {
    pub mode: Mode,
    pub size: Size,
    /// the day the view is showing (local day number)
    pub anchor: i64,
    /// small month view: the day whose events are listed under the grid
    pub selected: i64,
    pub popup: Option<Popup>,
    /// screen rect of every control / event drawn (used by the UI tests)
    pub rects: Vec<(String, Rect)>,
    scroll_done: bool,
    popup_rect: Option<Rect>,
    frame: u64,
    /// the occurrence an event link asked for, its card to open once it is laid out (CAL-056)
    jump: Option<Occ>,
    jump_at: Option<Rect>,
    /// the hour the time grid starts at after a jump
    scroll_hours: Option<f32>,
    /// "Import" chosen in the right-click menu of an event (CAL-034), handed out by `show`
    import_asked: Option<Occ>,
    /// moving and resizing by dragging (CAL-036 to CAL-038)
    drag: drag::State,
}

pub(crate) fn parse_hex(c: &str) -> Color32 {
    crate::drawing::parse_color(c).unwrap_or(theme::palette().accent)
}

/// "15 minutes before" for a reminder.
pub fn reminder_text(a: &crate::calendar::ics::Alarm) -> String {
    let say = |n: i64, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    match a.before {
        Some(0) => "at the start".into(),
        Some(b) if b > 0 && b % 86_400 == 0 => format!("{} before", say(b / 86_400, "day")),
        Some(b) if b > 0 && b % 3600 == 0 => format!("{} before", say(b / 3600, "hour")),
        Some(b) if b > 0 => format!("{} before", say((b + 59) / 60, "minute")),
        Some(b) => format!("{} after the start", say((-b + 59) / 60, "minute")),
        None => "set in another program".into(),
    }
}

pub fn rrule_text(rule: &str) -> String {
    let get = |k: &str| rule.split(';').find_map(|p| p.split_once('=').filter(|(a, _)| a.eq_ignore_ascii_case(k)).map(|(_, b)| b.to_string()));
    let n: i64 = get("INTERVAL").and_then(|v| v.parse().ok()).unwrap_or(1);
    let every = |one: &str, many: &str| if n == 1 { one.to_string() } else { format!("every {n} {many}") };
    let mut s = match get("FREQ").unwrap_or_default().to_ascii_uppercase().as_str() {
        "DAILY" => every("daily", "days"),
        "WEEKLY" => every("weekly", "weeks"),
        "MONTHLY" => every("monthly", "months"),
        "YEARLY" => every("yearly", "years"),
        _ => "repeating".into(),
    };
    if let Some(days) = get("BYDAY") {
        let names: Vec<&str> = days
            .split(',')
            .filter_map(|d| match d.trim_start_matches(|c: char| c == '-' || c == '+' || c.is_ascii_digit()) {
                "MO" => Some("Mon"),
                "TU" => Some("Tue"),
                "WE" => Some("Wed"),
                "TH" => Some("Thu"),
                "FR" => Some("Fri"),
                "SA" => Some("Sat"),
                "SU" => Some("Sun"),
                _ => None,
            })
            .collect();
        s.push_str(&format!(" on {}", names.join(", ")));
    }
    if let Some(c) = get("COUNT") {
        s.push_str(&format!(", {c} times"));
    }
    s
}

/// "Thu, 12 Nov 2026 · 14:00 – 15:30", "Fri, 20 Nov – Sun, 22 Nov 2026 (3 days)", …
pub fn when_text(o: &Occ) -> String {
    span_text(o.start, o.end, o.all_day)
}

/// [`when_text`] of a span: the end of an all-day one is exclusive.
pub fn span_text(start: i64, end: i64, all_day: bool) -> String {
    if all_day {
        let a = start.div_euclid(86_400);
        let b = (end - 1).div_euclid(86_400).max(a);
        if a == b {
            format!("{} · all day", t::long_date(a))
        } else {
            format!("{} – {} ({} days)", t::long_date(a), t::long_date(b), b - a + 1)
        }
    } else {
        let (sd, ss) = t::utc_to_local(start);
        let (ed, es) = t::utc_to_local(end);
        if sd == ed || (ed == sd + 1 && es == 0) {
            format!("{} · {} – {}", t::long_date(sd), t::hhmm(ss), if es == 0 && ed > sd { "24:00".into() } else { t::hhmm(es) })
        } else {
            format!("{} {} – {} {}", t::long_date(sd), t::hhmm(ss), t::long_date(ed), t::hhmm(es))
        }
    }
}

/// One event chip to draw: where, which occurrence, the key that tells it apart, and whether it shows its time.
struct ChipSpec<'a> {
    rect: Rect,
    occ: &'a Occ,
    key: String,
    show_time: bool,
    /// the day of the cell, column or list this chip is in
    day: i64,
    /// what the pointer is measured on when it is dragged
    grid: Grid,
    /// A day cell of the month: the entry has the smaller step of the marks (CFG-100).
    small: bool,
}

/// A button of the header's right group.
#[derive(Clone, Copy)]
enum HeaderTool {
    Spinner,
    Undo,
    New,
    Large,
    Settings,
}

impl HeaderTool {
    /// The room it takes, a little more than it will.
    fn width(self, ui: &Ui) -> f32 {
        match self {
            HeaderTool::Spinner => ui.spacing().interact_size.y + 2.0,
            HeaderTool::Undo => button_w(ui, "↶", true),
            HeaderTool::New => button_w(ui, "＋", true),
            HeaderTool::Large => button_w(ui, "⤢", true),
            HeaderTool::Settings => button_w(ui, "⚙", true),
        }
    }
}

/// The right group of the header, left to right: the spinner while loading, new event (when there is a calendar), the big tab (not in it), settings.
fn header_tools(store: &CalendarStore, large: bool) -> Vec<HeaderTool> {
    let mut v = vec![];
    if store.is_loading() {
        v.push(HeaderTool::Spinner);
    }
    if store.undo_title().is_some() {
        v.push(HeaderTool::Undo);
    }
    if !store.sources.is_empty() {
        v.push(HeaderTool::New);
    }
    if !large {
        v.push(HeaderTool::Large);
    }
    v.push(HeaderTool::Settings);
    v
}

/// The width a button with this text takes (a little more than it will).
fn button_w(ui: &Ui, text: &str, small: bool) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let w = ui.painter().layout_no_wrap(text.to_string(), font, Color32::WHITE).size().x;
    let pad = ui.spacing().button_padding.x * if small { 1.0 } else { 2.0 };
    w + pad * 2.0 + 2.0
}

impl CalendarView {
    pub fn new(size: Size) -> Self {
        let today = t::today();
        CalendarView {
            mode: Mode::Month,
            size,
            anchor: today,
            selected: today,
            popup: None,
            rects: vec![],
            scroll_done: false,
            popup_rect: None,
            frame: 0,
            jump: None,
            jump_at: None,
            scroll_hours: None,
            import_asked: None,
            drag: drag::State::default(),
        }
    }

    fn rec(&mut self, key: impl Into<String>, r: Rect) {
        self.rects.push((key.into(), r));
    }

    /// The window draws this view where the keys are not its (a pane without the focus): Ctrl+Z then
    /// takes nothing back (CAL-040).
    pub fn set_keys_elsewhere(&mut self, elsewhere: bool) {
        self.drag.keys_elsewhere = elsewhere;
    }

    fn week_start(&self, day: i64, monday: bool) -> i64 {
        week_start_of(day, monday)
    }

    /// Show the details popup of `occ` at `pos` (the sidebar's Calendar pane opens an event in
    /// the tab this way, LAY-033).
    pub fn open_popup(&mut self, occ: Occ, pos: Pos2) {
        self.popup = Some(Popup { occ, pos, opened_frame: self.frame, confirm: None });
    }

    fn header_nav(&mut self, ui: &mut Ui) {
        let b = ui.button("‹").on_hover_text("Previous");
        self.rec("prev", b.rect);
        if b.clicked() {
            self.step(-1);
        }
        let b = ui.button("Today");
        self.rec("today", b.rect);
        if b.clicked() {
            self.anchor = t::today();
            self.selected = self.anchor;
        }
        let b = ui.button("›").on_hover_text("Next");
        self.rec("next", b.rect);
        if b.clicked() {
            self.step(1);
        }
    }

    fn header_tool(&mut self, ui: &mut Ui, store: &CalendarStore, tool: HeaderTool) -> Option<CalAction> {
        let mut action = None;
        match tool {
            HeaderTool::Spinner => {
                ui.add(crate::spinner::Spinner::new());
            }
            HeaderTool::Undo => {
                let what = store.undo_title().unwrap_or_default();
                let b = ui.small_button("↶").on_hover_text(format!("Undo the move of “{what}” (Ctrl+Z)"));
                self.rec("undo", b.rect);
                if b.clicked() {
                    action = Some(CalAction::Undo);
                }
            }
            HeaderTool::New => {
                let b = ui.small_button("＋").on_hover_text("New event (or double-click a day or time)");
                self.rec("new", b.rect);
                if b.clicked() {
                    let day = if self.mode == Mode::Month { self.selected } else { self.anchor };
                    action = Some(CalAction::NewEventAt(new_event_start(day)));
                }
            }
            HeaderTool::Large => {
                let b = ui.small_button("⤢").on_hover_text("Open the calendar in a big tab");
                self.rec("large", b.rect);
                if b.clicked() {
                    action = Some(CalAction::OpenLarge);
                }
            }
            HeaderTool::Settings => {
                let b = ui.small_button("⚙").on_hover_text("Calendar settings");
                self.rec("settings", b.rect);
                if b.clicked() {
                    action = Some(CalAction::Settings);
                }
            }
        }
        action
    }

    /// Draw the whole panel. `large`: shown as a big tab (more room) instead of the sidebar.
    pub fn show(&mut self, ui: &mut Ui, store: &CalendarStore, monday: bool, large: bool) -> Option<CalAction> {
        self.frame += 1;
        self.rects.clear();
        self.drag.begin_frame();
        let mut action = None;
        // ---- header
        let title = match self.mode {
            Mode::Month => {
                let (y, m, _) = civil_from_days(self.anchor);
                format!("{} {y}", MONTHS[m as usize - 1])
            }
            Mode::Week => {
                let a = self.week_start(self.anchor, monday);
                let (y1, m1, d1) = civil_from_days(a);
                let (y2, m2, d2) = civil_from_days(a + 6);
                if m1 == m2 {
                    format!("{d1} – {d2} {} {y2}", &MONTHS[m2 as usize - 1][..3])
                } else if y1 == y2 {
                    format!("{d1} {} – {d2} {} {y2}", &MONTHS[m1 as usize - 1][..3], &MONTHS[m2 as usize - 1][..3])
                } else {
                    format!("{d1} {} {y1} – {d2} {} {y2}", &MONTHS[m1 as usize - 1][..3], &MONTHS[m2 as usize - 1][..3])
                }
            }
            Mode::Day => t::long_date(self.anchor),
        };
        let title_size = crate::fonts::px(if large { 18.0 } else { 14.0 });
        let title_text = egui::RichText::new(&title).size(title_size).color(theme::palette().text_strong);
        let tools = header_tools(store, large);
        let avail = ui.available_width();
        let title_w = ui.painter().layout_no_wrap(title.clone(), egui::FontId::proportional(title_size), Color32::WHITE).size().x;
        let nav_w = ["‹", "Today", "›"].iter().map(|t| button_w(ui, t, false)).sum::<f32>();
        let tools_w = tools.iter().map(|t| t.width(ui)).sum::<f32>();
        let gap = 3.0;
        if nav_w + title_w + tools_w + 6.0 * gap <= avail {
            // everything on one line
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                self.header_nav(ui);
                let r = ui.label(title_text).rect;
                self.rec("title", r);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for t in tools.iter().rev() {
                        action = self.header_tool(ui, store, *t).or(action.take());
                    }
                });
            });
        } else {
            // the buttons do not fit next to the title (LAY-019): the title on a line of its own, the buttons below it
            let r = ui.label(title_text).rect;
            self.rec("title", r);
            if nav_w + tools_w + 5.0 * gap <= avail {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    self.header_nav(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        for t in tools.iter().rev() {
                            action = self.header_tool(ui, store, *t).or(action.take());
                        }
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    self.header_nav(ui);
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for t in tools.iter() {
                        action = self.header_tool(ui, store, *t).or(action.take());
                    }
                });
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (m, label) in [(Mode::Month, "Month"), (Mode::Week, "Week"), (Mode::Day, "Day")] {
                let b = ui.selectable_label(self.mode == m, label);
                self.rec(format!("mode:{label}"), b.rect);
                if b.clicked() {
                    self.mode = m;
                    self.scroll_done = false;
                }
            }
            ui.separator();
            for (s, label, tip) in [(Size::Small, "S", "Small"), (Size::Medium, "M", "Medium: room for a few events per day"), (Size::Large, "L", "Large: big days for busy schedules")] {
                let b = ui.selectable_label(self.size == s, label).on_hover_text(tip);
                self.rec(format!("size:{label}"), b.rect);
                if b.clicked() {
                    self.size = s;
                    self.scroll_done = false;
                }
            }
        });
        if store.sources.is_empty() {
            ui.add_space(8.0);
            ui.label(egui::RichText::new("No calendars yet.").color(theme::palette().muted));
            let b = ui.button("Add a calendar…");
            self.rec("add-calendar", b.rect);
            if b.clicked() {
                action = Some(CalAction::Settings);
            }
        }
        ui.add_space(4.0);
        let mut clicked: Option<(Occ, Pos2)> = None;
        let mut create: Option<i64> = None;
        match self.mode {
            Mode::Month => self.month(ui, store, monday, large, &mut clicked, &mut create),
            Mode::Week => {
                let a = self.week_start(self.anchor, monday);
                self.time_grid(ui, store, (a..a + 7).collect(), large, &mut clicked, &mut create);
            }
            Mode::Day => {
                let d = self.anchor;
                self.time_grid(ui, store, vec![d], large, &mut clicked, &mut create);
            }
        }
        if let Some(start) = create {
            if store.sources.is_empty() {
                action = Some(CalAction::Settings);
            } else {
                action = Some(CalAction::NewEventAt(start));
            }
        }
        self.open_card(ui, clicked);
        if let Some(a) = self.popup_ui(ui, store) {
            action = Some(a);
        }
        if let Some(o) = self.import_asked.take() {
            action = Some(CalAction::Import(o));
        }
        if let Some(a) = self.drag.frame(ui, store, &mut self.rects) {
            action = Some(a);
        }
        action
    }

    /// Show `occ` in the mode the view has, its day and time, and open its card when it is drawn (CAL-056).
    pub fn jump_to(&mut self, occ: Occ) {
        self.show_day(occ.start_day());
        let hour = if occ.all_day { 0 } else { (t::utc_to_local(occ.start).1 / 3600 - 1).max(0) };
        self.scroll_hours = Some(hour as f32);
        self.jump = Some(occ);
    }

    /// Show the day `day` in the mode the view has.
    pub fn show_day(&mut self, day: i64) {
        self.anchor = day;
        self.selected = day;
        self.popup = None;
        self.scroll_done = false;
    }

    /// The card of the event that was clicked, or that a link asked for and is drawn now: at its place, or at its day's.
    fn open_card(&mut self, ui: &mut Ui, clicked: Option<(Occ, Pos2)>) {
        let jumped = self.jump.take().map(|occ| {
            let day = format!("day:{}", occ.start_day());
            let rect = self.jump_at.take().or_else(|| self.rects.iter().find(|(key, _)| *key == day).map(|r| r.1));
            if let Some(rect) = rect {
                ui.scroll_to_rect(rect, None);
            }
            (occ, rect.unwrap_or_else(|| ui.min_rect()).center())
        });
        if let Some((occ, pos)) = clicked.or(jumped) {
            self.popup = Some(Popup { occ, pos, opened_frame: self.frame, confirm: None });
        }
    }

    /// Keep the place of the occurrence a link asked for.
    fn mark_jump(&mut self, o: &Occ, rect: Rect) {
        if self.jump.as_ref() == Some(o) {
            self.jump_at.get_or_insert(rect);
        }
    }

    fn step(&mut self, dir: i64) {
        match self.mode {
            Mode::Month => {
                let (y, m, _) = civil_from_days(self.anchor);
                let (y2, m2) = t::add_months(y, m, dir as i32);
                self.anchor = days_from_civil(y2, m2, 1);
                self.selected = self.anchor;
            }
            Mode::Week => self.anchor += 7 * dir,
            Mode::Day => self.anchor += dir,
        }
    }

    fn chip(&mut self, ui: &mut Ui, chip: ChipSpec, store: &CalendarStore, clicked: &mut Option<(Occ, Pos2)>) {
        let ChipSpec { rect, occ: o, key, show_time, day, grid, small } = chip;
        let font = if small { theme::mark_font() } else { theme::body_font() };
        let Some(e) = store.event(o) else { return };
        let col = parse_hex(&store.sources[o.source].color);
        let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        if o.all_day {
            p.rect_filled(rect, CornerRadius::same(3), col.gamma_multiply(0.85));
        } else {
            p.rect_filled(rect, CornerRadius::same(3), col.gamma_multiply(0.22));
            p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(3.0, rect.height())), CornerRadius::same(1), col);
        }
        let label = if show_time && !o.all_day { format!("{} {}", t::hhmm(t::utc_to_local(o.start).1), e.summary) } else { e.summary.clone() };
        p.text(rect.left_center() + Vec2::new(if o.all_day { 4.0 } else { 6.0 }, 0.0), Align2::LEFT_CENTER, label, font, if o.all_day { Color32::WHITE } else { theme::palette().text });
        let resp = crate::clickable::ringed(ui, ui.interact(rect, ui.scope_id().with((&key, o.start)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand));
        self.rec(key, rect);
        self.mark_jump(o, rect);
        self.event_menu(&resp, o);
        if resp.clicked() {
            *clicked = Some((o.clone(), resp.interact_pointer_pos().unwrap_or(rect.center())));
        }
        if resp.drag_started() {
            if let Some(d) = CalDrag::new(store, o) {
                egui::DragAndDrop::set_payload(ui.ctx(), d);
            }
            self.drag.start(o, Kind::Move, grid, day, ui.input(|i| i.pointer.press_origin()).unwrap_or(rect.center()), store.why_not_movable(o));
        }
    }

    fn month(&mut self, ui: &mut Ui, store: &CalendarStore, monday: bool, large: bool, clicked: &mut Option<(Occ, Pos2)>, create: &mut Option<i64>) {
        let (y, m, _) = civil_from_days(self.anchor);
        let first = days_from_civil(y, m, 1);
        let start = self.week_start(first, monday);
        let rows = ((first - start + t::days_in_month(y, m) as i64) + 6) / 7;
        let occs = store.occurrences(start, start + rows * 7 - 1);
        let mut by_day: Vec<Vec<&Occ>> = vec![vec![]; (rows * 7) as usize];
        for o in &occs {
            for d in o.start_day().max(start)..=o.end_day().min(start + rows * 7 - 1) {
                by_day[(d - start) as usize].push(o);
            }
        }
        let (w, cw) = (ui.available_width(), ui.available_width() / 7.0);
        let avail_h = ui.available_height();
        let ch = match self.size {
            Size::Small => {
                if large {
                    44.0
                } else {
                    30.0
                }
            }
            Size::Medium => 74.0,
            Size::Large => {
                if large {
                    ((avail_h - 24.0) / rows as f32).max(130.0)
                } else {
                    120.0
                }
            }
        };
        // the cells hold text: they grow with it (a filled Large grid takes the room it has)
        let ch = if matches!(self.size, Size::Large) && large { ch } else { crate::fonts::px(ch) };
        // weekday header
        let (hr, _) = ui.allocate_exact_size(Vec2::new(w, crate::fonts::px(18.0)), Sense::hover());
        for i in 0..7 {
            let wd = if monday { i } else { (i + 6) % 7 };
            let name = if large { WEEKDAYS[wd] } else { &WEEKDAYS[wd][..2] };
            ui.painter().text(Pos2::new(hr.min.x + cw * (i as f32 + 0.5), hr.center().y), Align2::CENTER_CENTER, name, theme::body_font(), theme::palette().muted);
        }
        let today = t::today();
        let (grid, _) = ui.allocate_exact_size(Vec2::new(w, ch * rows as f32), Sense::hover());
        self.drag.month = Some(drag::MonthGeom { grid, cw, ch, first: start, rows });
        for i in 0..rows * 7 {
            let d = start + i;
            let r = Rect::from_min_size(grid.min + Vec2::new(cw * (i % 7) as f32, ch * (i / 7) as f32), Vec2::new(cw, ch)).shrink(1.0);
            let in_month = civil_from_days(d).1 == m;
            let resp = ui.interact(r, ui.scope_id().with(("cal-day", d)), Sense::click());
            let resp = crate::clickable::ringed(ui, resp);
            self.rec(format!("day:{d}"), r);
            let p = ui.painter();
            let bg = if self.size == Size::Small {
                Color32::TRANSPARENT
            } else if in_month {
                theme::palette().bg_secondary
            } else {
                theme::palette().bg_primary
            };
            p.rect_filled(r, CornerRadius::same(4), if resp.hovered() { theme::palette().bg_hover } else { bg });
            if self.size == Size::Small && d == self.selected {
                p.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.0, theme::palette().accent), egui::StrokeKind::Inside);
            }
            let num_pos = if self.size == Size::Small { Pos2::new(r.center().x, r.min.y + crate::fonts::px(10.0)) } else { Pos2::new(r.min.x + crate::fonts::px(12.0), r.min.y + crate::fonts::px(9.0)) };
            if d == today {
                p.circle_filled(num_pos, crate::fonts::px(9.0), theme::palette().accent);
            }
            let (_, _, dd) = civil_from_days(d);
            let numc = if d == today {
                Color32::WHITE
            } else if in_month {
                theme::palette().text
            } else {
                theme::palette().faint
            };
            p.text(num_pos, Align2::CENTER_CENTER, dd.to_string(), theme::body_font(), numc);
            let list = &by_day[i as usize];
            match self.size {
                Size::Small => {
                    let n = list.len().min(4);
                    let total = n as f32 * 6.0;
                    for (k, o) in list.iter().take(4).enumerate() {
                        let c = parse_hex(&store.sources[o.source].color);
                        p.circle_filled(Pos2::new(r.center().x - total / 2.0 + 3.0 + k as f32 * 6.0, r.max.y - 5.0), 2.2, c);
                    }
                    if resp.clicked() {
                        self.selected = d;
                    }
                    if resp.double_clicked() {
                        self.selected = d;
                        *create = Some(new_event_start(d));
                    }
                }
                _ => {
                    let chip_h = crate::fonts::px(if self.size == Size::Medium { 15.0 } else { 18.0 });
                    let fit = (((r.height() - crate::fonts::px(20.0)) / (chip_h + 2.0)).floor() as usize).max(1);
                    let shown = if list.len() > fit { fit - 1 } else { list.len() };
                    for (k, o) in list.iter().take(shown).enumerate() {
                        let cr = Rect::from_min_size(Pos2::new(r.min.x + 2.0, r.min.y + crate::fonts::px(19.0) + k as f32 * (chip_h + 2.0)), Vec2::new(r.width() - 4.0, chip_h));
                        let summary = store.event(o).map(|e| e.summary.clone()).unwrap_or_default();
                        let o2 = (*o).clone();
                        self.chip(ui, ChipSpec { rect: cr, occ: &o2, key: format!("event:{summary}:{d}"), show_time: true, day: d, grid: Grid::Month, small: true }, store, clicked);
                    }
                    if list.len() > shown {
                        let mr = Rect::from_min_size(Pos2::new(r.min.x + 2.0, r.min.y + crate::fonts::px(19.0) + shown as f32 * (chip_h + 2.0)), Vec2::new(r.width() - 4.0, chip_h));
                        let more = ui.interact(mr, ui.scope_id().with(("more", d)), Sense::click()).on_hover_text("Show this day");
                        let more = crate::clickable::ringed(ui, more);
                        ui.painter().text(mr.left_center() + Vec2::new(4.0, 0.0), Align2::LEFT_CENTER, format!("+{} more", list.len() - shown), theme::mark_font(), theme::palette().muted);
                        self.rec(format!("more:{d}"), mr);
                        if more.clicked() {
                            self.mode = Mode::Day;
                            self.anchor = d;
                            self.scroll_done = false;
                        }
                    }
                    if resp.double_clicked() {
                        *create = Some(new_event_start(d));
                    }
                }
            }
        }
        if self.size == Size::Small {
            // the selected day's events under the small grid
            ui.add_space(6.0);
            ui.label(egui::RichText::new(t::long_date(self.selected)).color(theme::palette().text_strong));
            let day_occ: Vec<Occ> = store.occurrences(self.selected, self.selected);
            if day_occ.is_empty() {
                ui.label(egui::RichText::new("No events").color(theme::palette().muted));
            }
            for o in day_occ {
                let Some(e) = store.event(&o) else { continue };
                let summary = e.summary.clone();
                let time = if o.all_day { "all day".to_string() } else { format!("{}–{}", t::hhmm(t::utc_to_local(o.start).1), t::hhmm(t::utc_to_local(o.end).1)) };
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), crate::fonts::px(22.0)), Sense::hover());
                let label_o = Occ { all_day: o.all_day, ..o.clone() };
                self.chip(ui, ChipSpec { rect: r, occ: &label_o, key: format!("agenda:{summary}"), show_time: false, day: self.selected, grid: Grid::Month, small: false }, store, clicked);
                ui.painter().text(r.right_center() - Vec2::new(6.0, 0.0), Align2::RIGHT_CENTER, time, theme::body_font(), if o.all_day { Color32::WHITE } else { theme::palette().muted });
            }
        }
    }

    fn time_grid(&mut self, ui: &mut Ui, store: &CalendarStore, days: Vec<i64>, large: bool, clicked: &mut Option<(Occ, Pos2)>, create: &mut Option<i64>) {
        let n = days.len();
        let w = ui.available_width();
        let gutter = 40.0;
        let col_w = (w - gutter) / n as f32;
        let today = t::today();
        let occs = store.occurrences(days[0], days[n - 1]);
        // day headers
        let (hr, _) = ui.allocate_exact_size(Vec2::new(w, crate::fonts::px(22.0)), Sense::hover());
        for (i, d) in days.iter().enumerate() {
            let r = Rect::from_min_size(Pos2::new(hr.min.x + gutter + col_w * i as f32, hr.min.y), Vec2::new(col_w, crate::fonts::px(22.0)));
            let (_, _, dd) = civil_from_days(*d);
            let label = format!("{} {dd}", WEEKDAYS[t::weekday(*d) as usize]);
            let resp = ui.interact(r, ui.scope_id().with(("cal-head", *d)), Sense::click()).on_hover_text("Show this day");
            let resp = crate::clickable::ringed(ui, resp);
            self.rec(format!("day:{d}"), r);
            if *d == today {
                ui.painter().rect_filled(r.shrink(2.0), CornerRadius::same(4), theme::palette().accent.gamma_multiply(0.35));
            }
            ui.painter().text(r.center(), Align2::CENTER_CENTER, label, theme::body_font(), if *d == today { theme::palette().text_strong } else { theme::palette().muted });
            if resp.clicked() && n > 1 {
                self.mode = Mode::Day;
                self.anchor = *d;
                self.scroll_done = false;
            }
        }
        // all-day lane
        let lane: Vec<Vec<Occ>> = days.iter().map(|d| occs.iter().filter(|o| o.all_day && o.start_day() <= *d && o.end_day() >= *d).cloned().collect()).collect();
        let rows = lane.iter().map(|l| l.len()).max().unwrap_or(0).min(4);
        if rows > 0 {
            let (lr, _) = ui.allocate_exact_size(Vec2::new(w, rows as f32 * crate::fonts::px(18.0) + 4.0), Sense::hover());
            self.drag.lane = Some(drag::LaneGeom { bounds: lr, x0: lr.min.x + gutter, col_w, days: days.clone() });
            ui.painter().text(Pos2::new(lr.min.x + 2.0, lr.min.y + 9.0), Align2::LEFT_CENTER, "all day", theme::mark_font(), theme::palette().faint);
            for (i, list) in lane.iter().enumerate() {
                for (k, o) in list.iter().take(rows).enumerate() {
                    let r = Rect::from_min_size(Pos2::new(lr.min.x + gutter + col_w * i as f32 + 1.0, lr.min.y + 2.0 + k as f32 * crate::fonts::px(18.0)), Vec2::new(col_w - 2.0, crate::fonts::px(18.0) - 2.0));
                    let summary = store.event(o).map(|e| e.summary.clone()).unwrap_or_default();
                    self.chip(ui, ChipSpec { rect: r, occ: o, key: format!("event:{summary}:{}", days[i]), show_time: false, day: days[i], grid: Grid::Lane, small: false }, store, clicked);
                }
            }
        }
        // hours
        let hour_h = match self.size {
            Size::Small => 20.0,
            Size::Medium => 36.0,
            Size::Large => 62.0,
        };
        let height = if large { ui.available_height().max(200.0) } else { 380.0 };
        let mut sa = egui::ScrollArea::vertical().id_salt(("cal-hours", large)).max_height(height).auto_shrink([false, false]);
        if !self.scroll_done {
            sa = sa.vertical_scroll_offset(self.scroll_hours.take().unwrap_or(7.0) * hour_h);
            self.scroll_done = true;
        }
        sa.show(ui, |ui| {
            let (gr, grid_resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0 * hour_h), Sense::click());
            let grid_resp = crate::clickable::pointer(grid_resp);
            let col_w = (gr.width() - gutter) / n as f32;
            self.rec("hours", gr);
            self.drag.hours = Some(drag::HoursGeom { gr, vis: gr.intersect(ui.clip_rect()), gutter, col_w, hour_h, days: days.clone() });
            // double-click an empty spot: a new event from the next half hour there
            if grid_resp.double_clicked() {
                if let Some(p) = grid_resp.interact_pointer_pos() {
                    let col = ((p.x - gr.min.x - gutter) / col_w).floor();
                    if col >= 0.0 && (col as usize) < n {
                        let secs = (((p.y - gr.min.y) / hour_h * 3600.0) as i64).clamp(0, 86_399);
                        *create = Some(next_half_hour(t::local_to_utc(days[col as usize], secs)));
                    }
                }
            }
            let p = ui.painter();
            for h in 0..24 {
                let y = gr.min.y + h as f32 * hour_h;
                p.line_segment([Pos2::new(gr.min.x + gutter, y), Pos2::new(gr.max.x, y)], Stroke::new(1.0, theme::palette().border));
                if h > 0 {
                    p.text(Pos2::new(gr.min.x + gutter - 4.0, y), Align2::RIGHT_CENTER, format!("{h:02}:00"), theme::mark_font(), theme::palette().faint);
                }
            }
            for i in 0..=n {
                let x = gr.min.x + gutter + col_w * i as f32;
                p.line_segment([Pos2::new(x, gr.min.y), Pos2::new(x, gr.max.y)], Stroke::new(1.0, theme::palette().border));
            }
            for (i, d) in days.iter().enumerate() {
                // timed events of this day, clipped to the day; overlapping ones side by side
                let mut items: Vec<(Occ, f32, f32)> = occs
                    .iter()
                    .filter(|o| !o.all_day && o.start_day() <= *d && o.end_day() >= *d)
                    .map(|o| {
                        let day0 = t::local_to_utc(*d, 0);
                        let day1 = t::local_to_utc(*d + 1, 0);
                        let s = (o.start.max(day0) - day0) as f32 / 3600.0;
                        let e = (o.end.min(day1) - day0) as f32 / 3600.0;
                        (o.clone(), s, e.max(s + 0.25))
                    })
                    .collect();
                items.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
                let mut cols: Vec<f32> = Vec::new(); // end time per column
                let mut placed: Vec<(usize, usize)> = Vec::new(); // (column, cluster id)
                let mut cluster = 0;
                let mut cluster_end = f32::MIN;
                let mut cluster_cols: Vec<usize> = Vec::new();
                for it in &items {
                    if it.1 >= cluster_end {
                        cluster += 1;
                        cols.clear();
                        cluster_cols.push(0);
                    }
                    let c = match cols.iter().position(|end| *end <= it.1) {
                        Some(c) => {
                            cols[c] = it.2;
                            c
                        }
                        None => {
                            cols.push(it.2);
                            cols.len() - 1
                        }
                    };
                    cluster_end = cluster_end.max(it.2);
                    let last = cluster_cols.len() - 1;
                    cluster_cols[last] = cluster_cols[last].max(cols.len());
                    placed.push((c, cluster - 1));
                }
                for (it, (c, cl)) in items.iter().zip(placed) {
                    let ncols = cluster_cols[cl].max(1) as f32;
                    let x0 = gr.min.x + gutter + col_w * i as f32 + 1.0;
                    let r = Rect::from_min_max(Pos2::new(x0 + (col_w - 2.0) * c as f32 / ncols, gr.min.y + it.1 * hour_h + 1.0), Pos2::new(x0 + (col_w - 2.0) * (c as f32 + 1.0) / ncols - 1.0, gr.min.y + it.2 * hour_h - 1.0));
                    let summary = store.event(&it.0).map(|e| e.summary.clone()).unwrap_or_default();
                    self.block(ui, r, &it.0, store, (format!("event:{summary}:{d}"), *d), clicked);
                }
                if *d == today {
                    let (_, secs) = t::utc_to_local(t::now());
                    let y = gr.min.y + secs as f32 / 3600.0 * hour_h;
                    let x0 = gr.min.x + gutter + col_w * i as f32;
                    ui.painter().line_segment([Pos2::new(x0, y), Pos2::new(x0 + col_w, y)], Stroke::new(1.5, theme::palette().link_missing));
                    ui.painter().circle_filled(Pos2::new(x0, y), 3.0, theme::palette().link_missing);
                }
            }
        });
    }

    fn block(&mut self, ui: &mut Ui, r: Rect, o: &Occ, store: &CalendarStore, (key, day): (String, i64), clicked: &mut Option<(Occ, Pos2)>) {
        let Some(e) = store.event(o) else { return };
        let col = parse_hex(&store.sources[o.source].color);
        let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
        p.rect_filled(r, CornerRadius::same(4), col.gamma_multiply(0.30));
        p.rect_filled(Rect::from_min_size(r.min, Vec2::new(3.0, r.height())), CornerRadius::same(1), col);
        let mut y = r.min.y + 2.0;
        let big = r.height() > 30.0;
        p.text(Pos2::new(r.min.x + 6.0, y), Align2::LEFT_TOP, &e.summary, theme::body_font(), theme::palette().text_strong);
        y += 14.0;
        if big {
            p.text(Pos2::new(r.min.x + 6.0, y), Align2::LEFT_TOP, format!("{} – {}", t::hhmm(t::utc_to_local(o.start).1), t::hhmm(t::utc_to_local(o.end).1)), theme::body_font(), theme::palette().muted);
            y += 13.0;
            if !e.location.is_empty() && r.height() > 44.0 {
                p.text(Pos2::new(r.min.x + 6.0, y), Align2::LEFT_TOP, &e.location, theme::body_font(), theme::palette().muted);
            }
        }
        let resp = crate::clickable::ringed(ui, ui.interact(r, ui.scope_id().with((&key, o.start)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand));
        self.mark_jump(o, r);
        if resp.drag_started() {
            if let Some(d) = CalDrag::new(store, o) {
                egui::DragAndDrop::set_payload(ui.ctx(), d);
            }
            self.drag.start(o, Kind::Move, Grid::Hours, day, ui.input(|i| i.pointer.press_origin()).unwrap_or(r.center()), store.why_not_movable(o));
        }
        // the top edge of the first block of an event over several days changes where it starts (CAL-042)
        if !o.all_day && o.start_day() != o.end_day() && o.start >= t::local_to_utc(day, 0) && r.height() > 14.0 {
            let strip = Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + 5.0));
            let edge = ui.interact(strip, ui.scope_id().with((&key, o.start, "resize-start")), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
            self.rec(key.replacen("event:", "resize-start:", 1), strip);
            if edge.drag_started() {
                self.drag.start(o, Kind::ResizeStart, Grid::Hours, day, ui.input(|i| i.pointer.press_origin()).unwrap_or(strip.center()), store.why_not_movable(o));
            }
        }
        // the bottom edge changes the length (CAL-037); a block that goes on the next day has it where it ends
        if !o.all_day && o.end <= t::local_to_utc(day + 1, 0) && r.height() > 14.0 {
            let strip = Rect::from_min_max(Pos2::new(r.min.x, r.max.y - 5.0), r.max);
            let edge = ui.interact(strip, ui.scope_id().with((&key, o.start, "resize")), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
            self.rec(key.replacen("event:", "resize:", 1), strip);
            if edge.drag_started() {
                self.drag.start(o, Kind::Resize, Grid::Hours, day, ui.input(|i| i.pointer.press_origin()).unwrap_or(strip.center()), store.why_not_movable(o));
            }
        }
        self.rec(key, r);
        self.event_menu(&resp, o);
        if resp.clicked() {
            *clicked = Some((o.clone(), resp.interact_pointer_pos().unwrap_or(r.center())));
        }
    }

    /// The right-click menu of an event: Import (CAL-034).
    fn event_menu(&mut self, resp: &egui::Response, o: &Occ) {
        let mut item = None;
        crate::clickable::menu_key::context_menu(resp, false, |ui| {
            let b = ui.button("Import").on_hover_text("Import the event as a note");
            item = Some(b.rect);
            if b.clicked() {
                self.import_asked = Some(o.clone());
                ui.close();
            }
            if crate::text_select::more_entries(ui) {
                ui.close();
            }
        });
        if let Some(r) = item {
            self.rec("menu-import", r);
        }
    }

    fn popup_ui(&mut self, ui: &mut Ui, store: &CalendarStore) -> Option<CalAction> {
        let Some(popup) = &self.popup else {
            self.popup_rect = None;
            return None;
        };
        let Some(e) = store.event(&popup.occ).cloned() else {
            self.popup = None;
            return None;
        };
        let src = store.sources[popup.occ.source].clone();
        let col = parse_hex(&src.color);
        let screen = ui.ctx().content_rect();
        let w = 330.0;
        let pos = Pos2::new((popup.pos.x + 12.0).min(screen.max.x - w - 12.0).max(screen.min.x + 4.0), (popup.pos.y - 20.0).clamp(screen.min.y + 4.0, (screen.max.y - 380.0).max(screen.min.y + 4.0)));
        let occ = popup.occ.clone();
        let series = e.rrule.is_some() || e.recurrence_id.is_some();
        let opened = popup.opened_frame;
        let mut close = false;
        let mut action = None;
        let confirm = popup.confirm;
        let mut new_confirm = confirm;
        let mut rects: Vec<(String, Rect)> = Vec::new();
        let area = egui::Area::new(egui::Id::unique("cal-event-popup")).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
            // the open event is one thing that Select all and the menu are about (TXT-011)
            let region = egui::Id::unique(("cal-event-text", &e.uid, occ.start));
            egui::Frame::popup(ui.style()).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                crate::text_select::region(ui, region, |ui| {
                    ui.set_width(w - 24.0);
                    let (bar, _) = ui.allocate_exact_size(Vec2::new(w - 24.0, 4.0), Sense::hover());
                    ui.painter().rect_filled(bar, CornerRadius::same(2), col);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        crate::text_select::label(ui, egui::Label::new(egui::RichText::new(if e.summary.is_empty() { "(no title)" } else { &e.summary }).heading().color(theme::palette().text_strong)).wrap());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            let b = ui.small_button("✕").on_hover_text("Close (Esc)");
                            rects.push(("popup-x".into(), b.rect));
                            if b.clicked() {
                                close = true;
                            }
                        });
                    });
                    let row = |ui: &mut Ui, label: &str, value: &str| {
                        ui.horizontal_top(|ui| {
                            popup_key(ui, label);
                            crate::text_select::label(ui, egui::Label::new(egui::RichText::new(value).color(theme::palette().text)).wrap());
                        });
                    };
                    row(ui, "When", &when_text(&occ));
                    if let Some(r) = &e.rrule {
                        row(ui, "Repeats", &rrule_text(r));
                    }
                    ui.horizontal(|ui| {
                        popup_key(ui, "Calendar");
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 4.5, col);
                        crate::text_select::label(ui, egui::Label::new(egui::RichText::new(&src.name)));
                    });
                    if !e.location.is_empty() {
                        row(ui, "Where", &e.location);
                    }
                    if !e.organizer.is_empty() {
                        row(ui, "Organizer", &e.organizer);
                    }
                    if !e.attendees.is_empty() {
                        row(ui, "Attendees", &e.attendees.join("\n"));
                    }
                    if !e.status.is_empty() {
                        row(ui, "Status", &e.status.to_lowercase());
                    }
                    if !e.categories.is_empty() {
                        row(ui, "Categories", &e.categories.join(", "));
                    }
                    if !e.alarms.is_empty() {
                        row(ui, "Reminders", &e.alarms.iter().map(reminder_text).collect::<Vec<_>>().join("\n"));
                    }
                    link_rows(ui, &e, &mut rects, &mut action);
                    if !e.description.is_empty() {
                        ui.separator();
                        egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                            crate::text_select::label(ui, egui::Label::new(egui::RichText::new(&e.description).color(theme::palette().text)).wrap());
                        });
                    }
                    ui.add_space(6.0);
                    if let Some(c) = confirm {
                        let name = if e.summary.is_empty() { "(no title)" } else { e.summary.as_str() };
                        let q = match c {
                            Confirm::All if series => format!("Delete “{name}” with all its repeats?"),
                            Confirm::All => format!("Delete “{name}”?"),
                            Confirm::One => format!("Delete only {} of “{name}”?", when_text(&occ)),
                        };
                        crate::text_select::label(ui, egui::Label::new(egui::RichText::new(q).color(theme::palette().text_strong)).wrap());
                        crate::text_select::label(ui, egui::Label::new(egui::RichText::new("A copy is kept, so it can be brought back by hand.").color(theme::palette().muted)));
                        ui.horizontal(|ui| {
                            let b = ui.button(egui::RichText::new("Delete").color(theme::palette().link_missing));
                            rects.push(("popup-confirm".into(), b.rect));
                            if b.clicked() {
                                action = Some(if c == Confirm::One { CalAction::DeleteOne(occ.clone()) } else { CalAction::Delete(occ.clone()) });
                                close = true;
                            }
                            let b = ui.button("Keep");
                            rects.push(("popup-keep".into(), b.rect));
                            if b.clicked() {
                                new_confirm = None;
                            }
                        });
                        return;
                    }
                    ui.horizontal(|ui| {
                        let b = ui.button("Close");
                        rects.push(("popup-close".into(), b.rect));
                        if b.clicked() {
                            close = true;
                        }
                        let b = ui.button("Import").on_hover_text("Import the event as a note");
                        rects.push(("popup-import".into(), b.rect));
                        if b.clicked() {
                            action = Some(CalAction::Import(occ.clone()));
                            close = true;
                        }
                        meeting_note_button(ui, store, &e, &occ, &mut rects, &mut action, &mut close);
                        copy_link_button(ui, &e, &occ, series, &mut rects);
                        if !series {
                            let b = ui.button("Edit").on_hover_text("Change the event or move it to another calendar");
                            rects.push(("popup-edit".into(), b.rect));
                            if b.clicked() {
                                action = Some(CalAction::Edit(occ.clone()));
                                close = true;
                            }
                            let b = ui.button(egui::RichText::new("Delete event").color(theme::palette().link_missing)).on_hover_text(format!("Remove it from “{}”", src.name));
                            rects.push(("popup-delete".into(), b.rect));
                            if b.clicked() {
                                new_confirm = Some(Confirm::All);
                            }
                        }
                    });
                    // a repeating event: this date only, or all of them (CAL-007)
                    if series {
                        series_buttons(ui, &occ, &src.name, &mut rects, &mut action, &mut close, &mut new_confirm);
                    }
                })
            });
        });
        self.rects.extend(rects);
        let r = area.response.rect;
        self.popup_rect = Some(r);
        close |= popup_dismissed(ui.ctx(), r, opened == self.frame);
        if close {
            self.popup = None;
        } else if let Some(p) = &mut self.popup {
            p.confirm = new_confirm;
        }
        action
    }
}

/// The rows of the event's addresses on its card: the join link when it is not the Link (CAL-055), and the Link.
fn link_rows(ui: &mut Ui, e: &crate::calendar::ics::Event, rects: &mut Vec<(String, Rect)>, action: &mut Option<CalAction>) {
    let join = crate::calendar::join::link(e).filter(|j| *j != e.url);
    let rows = [("Join", "popup-join", join), ("Link", "popup-url", Some(e.url.as_str()).filter(|u| !u.is_empty()))];
    for (label, key, address) in rows.into_iter().filter_map(|(l, k, a)| Some((l, k, a?))) {
        ui.horizontal(|ui| {
            popup_key(ui, label);
            let l = crate::text_select::link(ui, egui::Label::new(egui::RichText::new(address).color(theme::palette().link)).wrap());
            rects.push((key.into(), l.rect));
            if l.clicked() {
                *action = Some(CalAction::OpenUrl(address.to_string()));
            }
        });
    }
}

/// The link `[title · date](shale://event/…)` of an occurrence, for a note (CAL-057); none for a uid that no address can hold.
pub fn event_link_of(e: &crate::calendar::ics::Event, occ: &Occ, series: bool) -> Option<String> {
    let day = occ.start_day();
    let address = crate::event_link::address(&e.uid, series.then(|| civil_from_days(day)))?;
    let title = if e.summary.trim().is_empty() { crate::i18n::tr("tpl-event-fallback-title") } else { e.summary.clone() };
    Some(format!("[{}]({address})", crate::event_link::label(&format!("{title} · {}", t::long_date(day)))))
}

/// "Copy link" on the card of an event (CAL-057).
fn copy_link_button(ui: &mut Ui, e: &crate::calendar::ics::Event, occ: &Occ, series: bool, rects: &mut Vec<(String, Rect)>) {
    let Some(link) = event_link_of(e, occ, series) else { return };
    let b = ui.button(crate::i18n::tr("calendar-copy-link")).on_hover_text(crate::i18n::tr("calendar-copy-link-hover"));
    rects.push(("popup-copy-link".into(), b.rect));
    if b.clicked() {
        ui.ctx().copy_text(link);
    }
}

/// Esc, or a click somewhere else than `popup`, closes it (not the click that opened it). While a menu is open, Esc and a
/// press are the menu's, also a press on an entry outside the popup.
fn popup_dismissed(ctx: &egui::Context, popup: Rect, just_opened: bool) -> bool {
    let (esc, pressed, ptr) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.pointer.any_pressed(), i.pointer.interact_pos()));
    !egui::Popup::is_any_open(ctx) && (esc || (pressed && !just_opened && ptr.is_some_and(|p| !popup.contains(p))))
}

/// The word before a value of the event popup, in a column of one width.
fn popup_key(ui: &mut Ui, label: &str) {
    ui.add_sized([72.0, 16.0], |ui: &mut Ui| crate::text_select::label(ui, egui::Label::new(egui::RichText::new(label).color(theme::palette().muted))));
}

/// The buttons of a repeating event in the popup: change or delete this date only, or all repeats (CAL-007).
fn series_buttons(ui: &mut Ui, occ: &Occ, calendar: &str, rects: &mut Vec<(String, Rect)>, action: &mut Option<CalAction>, close: &mut bool, new_confirm: &mut Option<Confirm>) {
    ui.horizontal(|ui| {
        let b = ui.button("Edit this date").on_hover_text("Change only this date; the other repeats stay as they are");
        rects.push(("popup-edit-one".into(), b.rect));
        if b.clicked() {
            *action = Some(CalAction::EditOne(occ.clone()));
            *close = true;
        }
        let b = ui.button("Edit all repeats").on_hover_text("Change the repeating event: its times, how it repeats, its reminders");
        rects.push(("popup-edit".into(), b.rect));
        if b.clicked() {
            *action = Some(CalAction::Edit(occ.clone()));
            *close = true;
        }
    });
    ui.horizontal(|ui| {
        let b = ui.button(egui::RichText::new("Delete this date").color(theme::palette().link_missing)).on_hover_text("Remove only this date; the other repeats stay");
        rects.push(("popup-delete-one".into(), b.rect));
        if b.clicked() {
            *new_confirm = Some(Confirm::One);
        }
        let b = ui.button(egui::RichText::new("Delete all repeats").color(theme::palette().link_missing)).on_hover_text(format!("Remove it, with all its repeats, from “{calendar}”"));
        rects.push(("popup-delete".into(), b.rect));
        if b.clicked() {
            *new_confirm = Some(Confirm::All);
        }
    });
}

/// "Meeting note" in the popup of an event that a note was made from (CAL-046, TPL-083): it opens the note.
fn meeting_note_button(ui: &mut Ui, store: &CalendarStore, e: &crate::calendar::ics::Event, occ: &Occ, rects: &mut Vec<(String, Rect)>, action: &mut Option<CalAction>, close: &mut bool) {
    let Some(note) = store.note_of(e, occ) else { return };
    let b = ui.button(crate::i18n::tr("calendar-meeting-note")).on_hover_text(crate::i18n::tr("calendar-meeting-note-hover"));
    rects.push(("popup-meeting-note".into(), b.rect));
    if b.clicked() {
        *action = Some(CalAction::OpenNote(note.clone()));
        *close = true;
    }
}

#[cfg(test)]
mod tests;
