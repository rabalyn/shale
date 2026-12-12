//! The event step and its planner (PAL-042, PAL-043, CAL-045, #1215): what the step lists and how the planner moves, as data and pure
//! functions. The palette imports no feature, so the events come in as [`EventRow`]s that the app made from the calendar, and the answer
//! is the index of a row. Nothing here reads the calendar or makes a request; the drawing is `planner_ui`.

use crate::time as t;

/// One occurrence of a calendar event as the step shows it (PAL-042).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventRow {
    /// what identifies the event across a reload of the calendars: its key (uid, and the date of a repeating one)
    pub key: String,
    pub title: String,
    pub location: String,
    /// the name of the calendar, the tag at the right of the line
    pub calendar: String,
    /// the colour of the calendar, `#rrggbb`
    pub color: String,
    /// UTC seconds (all-day: days × 86 400)
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// the local day the occurrence starts on
    pub day: i64,
    /// one occurrence of a repeating event
    pub recurring: bool,
    /// the person declined: left out of the step, greyed in the planner
    pub declined: bool,
    /// the names and addresses of the people, for the search
    pub people: String,
    /// the replies of the own addresses when more than one is invited, as text; empty otherwise (CAL-047)
    pub own: String,
}

/// What the event step lists: the occurrences of about one year before and after today, by start (CAL-045).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventList {
    pub rows: Vec<EventRow>,
    /// the local day number of today
    pub today: i64,
    /// UTC seconds now
    pub now: i64,
    /// the setting `week_starts_monday` (CAL-046)
    pub week_monday: bool,
    /// the time (UTC seconds) the data is from when it is older than it should be: the step says "as of" it (TPL-084)
    pub as_of: Option<i64>,
    /// the generation of the calendar store the rows were made from: the box makes them again when it moves (TPL-084)
    pub generation: u64,
}

/// What the step answers with (PAL-042).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventPick {
    /// the occurrence with this key (`EventRow::key`)
    Row(String),
    /// "No event"
    None,
}

/// The id of the line of "Planner…", of "No event" and of "Refresh"; the line of an occurrence has the number of its row.
pub(super) const PLANNER: &str = "planner";
pub(super) const NONE: &str = "none";
pub(super) const REFRESH: &str = "refresh";

/// How far from today the planner and the search look (CAL-045): one year each way.
pub const SEARCH_DAYS: i64 = 365;
/// The most lines a typed filter shows.
const MAX_LINES: usize = 50;

/// `YYYY-MM-DD` of a local day.
pub fn date_text(day: i64) -> String {
    let (y, m, d) = t::civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

impl EventRow {
    /// `HH:mm` of the start, or the word for an all-day event.
    pub fn time_text(&self) -> String {
        if self.all_day {
            return crate::i18n::tr("palette-event-all-day");
        }
        let secs = t::utc_to_local(self.start).1;
        format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60)
    }

    /// The line of the step: "time · title", with the date in front when it is not `today`, and the repeat icon of a repeating event.
    pub fn label(&self, today: i64) -> String {
        let title = if self.title.trim().is_empty() { crate::i18n::tr("palette-event-untitled") } else { self.title.clone() };
        let date = if self.day == today { String::new() } else { format!("{} ", date_text(self.day)) };
        let repeat = if self.recurring { " 🔁" } else { "" };
        format!("{date}{} · {title}{repeat}", self.time_text())
    }

    /// Does the occurrence match every word of `query` in its title, place or people, case ignored (CAL-045)?
    fn matches(&self, query: &str) -> bool {
        let hay = format!("{}\n{}\n{}", self.title, self.location, self.people).to_lowercase();
        query.to_lowercase().split_whitespace().all(|w| hay.contains(w))
    }
}

impl EventList {
    /// The rows of today that are not declined: those that are not over first, by start, then the ones that are (PAL-042: now and next on top).
    pub fn today_rows(&self) -> Vec<usize> {
        let mut rows: Vec<usize> = (0..self.rows.len()).filter(|i| self.rows[*i].day == self.today && !self.rows[*i].declined).collect();
        rows.sort_by_key(|i| (self.rows[*i].end <= self.now && !self.rows[*i].all_day, self.rows[*i].start));
        rows
    }

    /// The rows for the text typed in the field of the step: with no text those of today, else the ones that match within a year of today (declined left
    /// out), the next ones first and then the past ones, nearest first, at most 50 (PAL-042).
    pub fn typed(&self, text: &str) -> Vec<usize> {
        if text.trim().is_empty() {
            return self.today_rows();
        }
        let mut rows: Vec<usize> = self.search(text).into_iter().filter(|i| !self.rows[*i].declined).collect();
        rows.sort_by_key(|i| {
            let r = &self.rows[*i];
            let past = r.start < self.now;
            (past, if past { self.now - r.start } else { r.start - self.now })
        });
        rows.truncate(MAX_LINES);
        rows
    }

    /// The rows whose title, place or people match `query`, within a year before and after today, by start; declined ones are in it (CAL-045).
    pub fn search(&self, query: &str) -> Vec<usize> {
        let window = (self.today - SEARCH_DAYS)..=(self.today + SEARCH_DAYS);
        (0..self.rows.len()).filter(|i| window.contains(&self.rows[*i].day) && self.rows[*i].matches(query)).collect()
    }

    /// The lines of the step for `text`: (id, label, tag at the right). The rows, then "Planner…", "No event" and, when the data is old, "Refresh".
    pub fn lines(&self, text: &str) -> Vec<(String, String, String)> {
        use crate::i18n::tr;
        let mut out: Vec<(String, String, String)> = self.typed(text).into_iter().map(|i| (i.to_string(), self.rows[i].label(self.today), self.rows[i].calendar.clone())).collect();
        out.push((PLANNER.to_string(), tr("palette-event-planner"), tr("palette-event-planner-key")));
        out.push((NONE.to_string(), tr("palette-event-none"), String::new()));
        if self.as_of.is_some() {
            out.push((REFRESH.to_string(), tr("palette-event-refresh"), String::new()));
        }
        out
    }
}

/// The answer a line stands for.
pub(super) fn pick_of(list: &EventList, id: &str) -> Option<EventPick> {
    match id {
        NONE => Some(EventPick::None),
        PLANNER | REFRESH => None,
        other => other.parse::<usize>().ok().and_then(|i| list.rows.get(i)).map(|r| EventPick::Row(r.key.clone())),
    }
}

impl EventList {
    /// The row that the line `id` of [`EventList::lines`] stands for.
    pub(super) fn row_of(&self, id: &str) -> Option<&EventRow> {
        id.parse::<usize>().ok().and_then(|i| self.rows.get(i))
    }
}

/// How much the planner shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlanMode {
    Day,
    Week,
    Month,
}

/// The first day of the week of `day` (the setting `week_starts_monday` says which, CAL-046).
pub fn week_start(day: i64, monday: bool) -> i64 {
    let w = i64::from(t::weekday(day));
    day - if monday { w } else { (w + 1) % 7 }
}

/// The planner (PAL-043): the range it shows, the day and the event that are selected, and whether the search field has the keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planner {
    pub mode: PlanMode,
    /// a day of the range shown
    pub anchor: i64,
    /// the selected day
    pub cursor: i64,
    /// the selected row
    pub sel: Option<usize>,
    pub searching: bool,
}

impl Planner {
    /// The planner as it opens: the week of today, with the first event of today selected.
    pub fn new(list: &EventList) -> Planner {
        let mut p = Planner { mode: PlanMode::Week, anchor: list.today, cursor: list.today, sel: None, searching: false };
        p.sel = p.events_on(&list.rows, list.today).first().copied();
        p
    }

    fn month_of(&self) -> (i32, u32) {
        let (y, m, _) = t::civil_from_days(self.anchor);
        (y, m)
    }

    /// The days of the range, in order: one, the seven of the week, or the whole weeks that hold the month.
    pub fn days(&self, monday: bool) -> Vec<i64> {
        match self.mode {
            PlanMode::Day => vec![self.anchor],
            PlanMode::Week => (0..7).map(|i| week_start(self.anchor, monday) + i).collect(),
            PlanMode::Month => {
                let (y, m) = self.month_of();
                let (first, last) = (t::days_from_civil(y, m, 1), t::days_from_civil(y, m, t::days_in_month(y, m)));
                let start = week_start(first, monday);
                (start..week_start(last, monday) + 7).collect()
            }
        }
    }

    /// The range as text: a date, the first and the last day of the week, or the month.
    pub fn range_text(&self, monday: bool) -> String {
        let days = self.days(monday);
        match self.mode {
            PlanMode::Day => date_text(self.anchor),
            PlanMode::Week => format!("{} – {}", date_text(days[0]), date_text(days[6])),
            PlanMode::Month => {
                let (y, m) = self.month_of();
                format!("{y:04}-{m:02}")
            }
        }
    }

    /// PgUp (-1) and PgDn (1): the range before or after, a day, a week or a month; the selected day goes with it.
    pub fn page(&mut self, dir: i64) {
        self.anchor = match self.mode {
            PlanMode::Day => self.anchor + dir,
            PlanMode::Week => self.anchor + 7 * dir,
            PlanMode::Month => {
                let (y, m, d) = t::civil_from_days(self.anchor);
                let n = i64::from(y) * 12 + i64::from(m) - 1 + dir;
                let (ny, nm) = ((n.div_euclid(12)) as i32, (n.rem_euclid(12)) as u32 + 1);
                t::days_from_civil(ny, nm, d.min(t::days_in_month(ny, nm)))
            }
        };
        self.cursor = self.anchor;
        self.sel = None;
    }

    /// D, W and M: the range around the selected day.
    pub fn set_mode(&mut self, mode: PlanMode) {
        self.mode = mode;
        self.anchor = self.cursor;
    }

    /// The rows that start on `day`, by start.
    pub fn events_on(&self, rows: &[EventRow], day: i64) -> Vec<usize> {
        let mut on: Vec<usize> = (0..rows.len()).filter(|i| rows[*i].day == day).collect();
        on.sort_by_key(|i| rows[*i].start);
        on
    }

    /// Left (-1) and Right (1): the day before or after, with its first event selected; the range moves when the day is outside it.
    pub fn day_step(&mut self, delta: i64, list: &EventList) {
        self.cursor += delta;
        if !self.days(list.week_monday).contains(&self.cursor) {
            self.anchor = self.cursor;
        }
        self.sel = self.events_on(&list.rows, self.cursor).first().copied();
    }

    /// Up (-1) and Down (1): the event before or after in the range shown, by day and start; the day of it is selected.
    pub fn event_step(&mut self, delta: i64, list: &EventList) {
        let days = self.days(list.week_monday);
        let flat: Vec<usize> = days.iter().flat_map(|d| self.events_on(&list.rows, *d)).collect();
        if flat.is_empty() {
            return;
        }
        let at = self.sel.and_then(|s| flat.iter().position(|i| *i == s));
        let next = match at {
            Some(p) => (p as i64 + delta).clamp(0, flat.len() as i64 - 1) as usize,
            None if delta < 0 => flat.len() - 1,
            None => 0,
        };
        self.sel = Some(flat[next]);
        self.cursor = list.rows[flat[next]].day;
    }
}
