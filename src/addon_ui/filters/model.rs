//! The filters of a tree view (EXT-124), as a model with no egui in it: what a filter is, how the chips of a view are combined (different
//! filters AND, the values of one filter OR), how an item is read for the declared filters, and the lists of values the menu offers.
//! Every value comes from a note, so it is hostile input: control characters are blanks and a value is cut to [`MAX_VALUE`] characters
//! when it is read.

use crate::addon_ui::tree::item::{clean, elapsed, Date, Item, StateType};
use crate::properties::{segments, Segment};
use crate::time::{civil_from_days, days_from_civil};
use shale_source_protocol::{FilterKind, NoteLayout, ViewDecl, ViewFilter};
use std::collections::{BTreeMap, HashMap};

/// The most chips of one view.
pub const MAX_CHIPS: usize = crate::vault_state::TREE_MAX_CHIPS;
/// The longest value that is kept (characters).
pub const MAX_VALUE: usize = crate::addon_ui::tree::item::MAX_PART;
/// The most values of one declared filter that one note gives.
const MAX_PER_ITEM: usize = 64;
/// The most distinct values of one filter that the menu lists.
pub const MAX_LISTED: usize = 20_000;
/// The greatest number of days, months or years of a rule.
pub const MAX_N: u32 = 9999;
/// What a value is called that has no group.
pub const NO_GROUP: &str = "No group";

/// What a view declares and the filters are made from: the `view` of the family's layout and the prefixes of its tag lists.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Spec {
    pub view: ViewDecl,
    /// The list keys of the layout of which only the entries with a prefix are the add-on's (`tags` with `zammad/`).
    pub prefixes: Vec<(String, String)>,
    /// The key that holds the address of the item at its source (EXT-125): the tree's menu offers "Open in <add-on>" from it.
    pub source_url_key: Option<String>,
}

impl Spec {
    pub fn of(layout: &NoteLayout) -> Option<Spec> {
        let view = layout.view.clone()?;
        Some(Spec { view, prefixes: layout.prefix_lists.iter().map(|p| (p.key.clone(), p.prefix.clone())).collect(), source_url_key: layout.source_url_key.clone() })
    }

    pub fn filters(&self) -> &[ViewFilter] {
        &self.view.filters
    }

    /// The time filters need a date, the state filter a state type.
    pub fn has_time(&self) -> bool {
        self.view.date_key.is_some()
    }

    pub fn has_state(&self) -> bool {
        self.view.state_type_key.is_some()
    }

    fn prefix_of(&self, key: &str) -> Option<&str> {
        self.prefixes.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, p)| p.as_str())
    }
}

/// What names a declared filter in the saved state: its kind, its keys and the note it reads through. A manifest that changes any of them
/// has another filter, and a chip of the old one is dropped.
pub fn identity(f: &ViewFilter) -> String {
    let via = f.via.as_ref().map(|v| format!("{}@{}", v.key, v.family)).unwrap_or_default();
    format!("{}\u{1f}{}\u{1f}{via}", f.kind.as_str(), f.keys.join(","))
}

/// The unit of a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Days,
    Months,
    Years,
}

impl Unit {
    pub const ALL: [Unit; 3] = [Unit::Days, Unit::Months, Unit::Years];

    pub fn code(self) -> &'static str {
        match self {
            Unit::Days => "days",
            Unit::Months => "months",
            Unit::Years => "years",
        }
    }

    pub fn parse(code: &str) -> Option<Unit> {
        Unit::ALL.into_iter().find(|u| u.code() == code)
    }

    /// `3 months`, `1 year`.
    pub fn count(self, n: u32) -> String {
        let code = self.code();
        if n == 1 {
            format!("1 {}", &code[..code.len() - 1])
        } else {
            format!("{n} {code}")
        }
    }
}

/// The local day of today, which the time rules count from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Today {
    pub ymd: (i32, u32, u32),
    pub days: i64,
}

impl Today {
    pub fn of_days(days: i64) -> Today {
        Today { ymd: civil_from_days(days), days }
    }
}

/// A rule on the date of an item (EXT-124). The age is the one the tree shows (`tree::item::elapsed`): whole days, whole calendar months, a
/// year is twelve months. At the border: **younger than N** is an age of fewer than N whole units (younger than 3 months shows "today",
/// "N d", "1 mo" and "2 mo"), **older than N** an age of N whole units or more ("3 mo" and up), so every item with a date that is not in the
/// future is one or the other; a date in the future is younger than anything and older than nothing. **This year** is the local calendar
/// year of today. **Between** has both days in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeRule {
    ThisYear,
    Younger(u32, Unit),
    Older(u32, Unit),
    /// The first and the last local day (day numbers), the first not after the last.
    Between(i64, i64),
}

impl TimeRule {
    /// A range of two days in any order.
    pub fn between(a: i64, b: i64) -> TimeRule {
        TimeRule::Between(a.min(b), a.max(b))
    }

    pub fn matches(&self, date: &Date, today: Today) -> bool {
        let value = |unit: Unit, days: i64, months: i64| match unit {
            Unit::Days => days,
            Unit::Months => months,
            Unit::Years => months / 12,
        };
        match *self {
            TimeRule::ThisYear => date.year == today.ymd.0,
            TimeRule::Younger(n, unit) => elapsed(date, today.ymd).is_none_or(|(d, m)| value(unit, d, m) < i64::from(n)),
            TimeRule::Older(n, unit) => elapsed(date, today.ymd).is_some_and(|(d, m)| value(unit, d, m) >= i64::from(n)),
            TimeRule::Between(a, b) => (a..=b).contains(&date.days()),
        }
    }

    /// The words of the chip: `this year`, `younger than 3 months`, `2026-01-01 to 2026-02-01`.
    pub fn words(&self) -> String {
        match *self {
            TimeRule::ThisYear => "this year".to_string(),
            TimeRule::Younger(n, u) => format!("younger than {}", u.count(n)),
            TimeRule::Older(n, u) => format!("older than {}", u.count(n)),
            TimeRule::Between(a, b) => format!("{} to {}", iso(a), iso(b)),
        }
    }
}

/// `2026-01-05` for a day number.
pub fn iso(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// One chip: a value of a filter (EXT-124).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chip {
    Time(TimeRule),
    State(StateType),
    /// A group by its path; the empty path is "No group". It includes the groups below it.
    Group(Vec<String>),
    /// A value of the declared filter at this index of the view; none is the items that have no value.
    Declared(usize, Option<String>),
}

/// Which filter a chip belongs to: the values of one filter are OR, the filters AND.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Slot {
    Time,
    State,
    Group,
    Declared(usize),
}

impl Chip {
    pub fn slot(&self) -> Slot {
        match self {
            Chip::Time(_) => Slot::Time,
            Chip::State(_) => Slot::State,
            Chip::Group(_) => Slot::Group,
            Chip::Declared(i, _) => Slot::Declared(*i),
        }
    }

    /// The text of the chip: the name of the filter and the value.
    pub fn words(&self, spec: &Spec) -> String {
        match self {
            Chip::Time(r) => format!("Time: {}", r.words()),
            Chip::State(s) => format!("State: {}", state_word(*s)),
            Chip::Group(p) => format!("Group: {}", group_label(p)),
            Chip::Declared(i, v) => {
                let label = spec.filters().get(*i).map(|f| f.label.as_str()).unwrap_or("Filter");
                format!("{label}: {}", v.as_deref().unwrap_or("None"))
            }
        }
    }
}

pub fn state_word(s: StateType) -> &'static str {
    match s {
        StateType::Open => "open",
        StateType::Pending => "pending",
        StateType::Closed => "closed",
        StateType::Unknown => "unknown",
    }
}

pub const STATES: [StateType; 4] = [StateType::Open, StateType::Pending, StateType::Closed, StateType::Unknown];

/// `A / B` for the group `A::B`; "No group" for the empty path.
pub fn group_label(path: &[String]) -> String {
    if path.is_empty() {
        NO_GROUP.to_string()
    } else {
        path.join(" / ")
    }
}

/// The chips of a view, in the order they were added; no chip twice and at most [`MAX_CHIPS`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chips {
    list: Vec<Chip>,
}

impl Chips {
    pub fn from_list(list: Vec<Chip>) -> Chips {
        let mut chips = Chips::default();
        for c in list {
            chips.add(c);
        }
        chips
    }

    pub fn list(&self) -> &[Chip] {
        &self.list
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn contains(&self, chip: &Chip) -> bool {
        self.list.contains(chip)
    }

    /// Adds a chip that is not there yet; whether it was added (not when the list is full).
    pub fn add(&mut self, chip: Chip) -> bool {
        if self.list.len() >= MAX_CHIPS || self.contains(&chip) {
            return false;
        }
        self.list.push(chip);
        true
    }

    pub fn remove(&mut self, chip: &Chip) -> bool {
        let before = self.list.len();
        self.list.retain(|c| c != chip);
        self.list.len() != before
    }

    /// A chip that is there goes, one that is not comes.
    pub fn toggle(&mut self, chip: Chip) {
        if !self.remove(&chip) {
            self.add(chip);
        }
    }

    pub fn clear(&mut self) {
        self.list.clear();
    }

    /// Only this chip of its filter: the other values of the same filter go.
    pub fn set_only(&mut self, chip: Chip) {
        let slot = chip.slot();
        self.list.retain(|c| c.slot() != slot);
        self.add(chip);
    }
}

/// The chips of a view made ready to test items with.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    time: Vec<TimeRule>,
    state: Vec<StateType>,
    group: Vec<Vec<String>>,
    declared: BTreeMap<usize, Vec<Option<String>>>,
}

impl Selection {
    pub fn of(chips: &Chips) -> Selection {
        let mut s = Selection::default();
        for c in chips.list() {
            match c {
                Chip::Time(r) => s.time.push(*r),
                Chip::State(t) => s.state.push(*t),
                Chip::Group(p) => s.group.push(p.clone()),
                Chip::Declared(i, v) => s.declared.entry(*i).or_default().push(v.clone()),
            }
        }
        s
    }

    pub fn is_empty(&self) -> bool {
        self.time.is_empty() && self.state.is_empty() && self.group.is_empty() && self.declared.is_empty()
    }

    /// Whether the item passes every filter that has a chip: it matches at least one value of each. An item without a date matches no time
    /// rule.
    pub fn passes(&self, item: &Item, today: Today) -> bool {
        let f = &item.fields;
        (self.time.is_empty() || f.date.as_ref().is_some_and(|d| self.time.iter().any(|r| r.matches(d, today))))
            && (self.state.is_empty() || self.state.contains(&f.state_type))
            && (self.group.is_empty() || self.group.iter().any(|p| if p.is_empty() { f.group.is_empty() } else { f.group.starts_with(p) }))
            && self.declared.iter().all(|(i, wanted)| {
                let have = f.declared.get(*i).map(Vec::as_slice).unwrap_or_default();
                wanted.iter().any(|w| match w {
                    Some(v) => have.iter().any(|h| h == v),
                    None => have.is_empty(),
                })
            })
    }
}

// ---------------------------------------------------------------- reading a note

fn cut(value: &str) -> String {
    clean(value)
}

/// The name of a person that a value shows: the display of a link (`[[People/Ann|Ann Lee]]` is `Ann Lee`), the name of the note when the
/// link has no display, else the text of the value.
fn person_names(entry: &str) -> Vec<String> {
    let parts = segments(entry);
    let named: Vec<String> = parts
        .iter()
        .filter_map(|s| match s {
            Segment::Note { label, target, .. } => {
                let last = target.rsplit('/').next().unwrap_or(target);
                let stem = last.strip_suffix(".md").unwrap_or(last);
                Some(if label.trim().is_empty() || label == target { stem.to_string() } else { label.clone() })
            }
            _ => None,
        })
        .collect();
    if named.is_empty() {
        vec![entry.to_string()]
    } else {
        named
    }
}

fn entries<'a>(values: &'a [(String, Vec<String>)], key: &'a str) -> impl Iterator<Item = &'a String> {
    values.iter().filter(move |(k, _)| k.eq_ignore_ascii_case(key)).flat_map(|(_, v)| v.iter())
}

/// The values a note gives a filter of `kind`: for each of the `keys`, each entry (a list is entries), cleaned, empty ones and doubles left
/// out. A `tag` shows the entries that start with the layout's prefix of the key, without it.
fn read_values(kind: &FilterKind, keys: &[String], values: &[(String, Vec<String>)], prefix_of: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in keys {
        for entry in entries(values, key) {
            let texts: Vec<String> = match kind {
                FilterKind::Person => person_names(entry),
                FilterKind::Tag => match prefix_of(key) {
                    Some(prefix) => entry.strip_prefix(prefix.as_str()).map(|t| vec![t.to_string()]).unwrap_or_default(),
                    None => vec![entry.clone()],
                },
                _ => vec![entry.clone()],
            };
            for t in texts {
                let t = cut(&t);
                if !t.is_empty() && !out.contains(&t) && out.len() < MAX_PER_ITEM {
                    out.push(t);
                }
            }
        }
    }
    out
}

/// What a note gives the declared filters of the view: per filter its values, and for a filter with a `via` (whose values are the other
/// note's) the target of the link that `via.key` holds.
pub fn declared_of(spec: &Spec, values: &[(String, Vec<String>)]) -> (Vec<Vec<String>>, Vec<Option<String>>) {
    let prefix = |key: &str| spec.prefix_of(key).map(str::to_string);
    let mut declared = Vec::new();
    let mut links = Vec::new();
    for f in spec.filters() {
        match &f.via {
            None => {
                declared.push(read_values(&f.kind, &f.keys, values, &prefix));
                links.push(None);
            }
            Some(via) => {
                declared.push(Vec::new());
                links.push(entries(values, &via.key).find_map(|e| {
                    segments(e).into_iter().find_map(|s| match s {
                        Segment::Note { target, .. } => Some(target),
                        _ => None,
                    })
                }));
            }
        }
    }
    (declared, links)
}

/// What the note that a `via` link leads to gives the filter `f` (the keys are that note's, no prefixes).
pub fn via_values(f: &ViewFilter, values: &[(String, Vec<String>)]) -> Vec<String> {
    read_values(&f.kind, &f.keys, values, &|_| None)
}

// ---------------------------------------------------------------- the values the menu offers

/// A value that the menu offers, with how many items have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry<K> {
    pub key: K,
    pub label: String,
    /// The label in lower case, for the search field.
    pub lower: String,
    pub count: usize,
}

fn entry<K>(key: K, label: String, count: usize) -> Entry<K> {
    Entry { key, lower: label.to_lowercase(), label, count }
}

/// The values found in the items, sorted, with counts: what the filter menu lists (EXT-124).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    /// Every group that an item is in or below, by path, and "No group" last.
    pub groups: Vec<Entry<Vec<String>>>,
    /// How many items have each state type, in the order of [`STATES`].
    pub states: [usize; 4],
    /// Per declared filter its values; for a filter with a `via` "None" comes first.
    pub declared: Vec<Vec<Entry<Option<String>>>>,
}

impl Catalog {
    pub fn of(items: &[Item], spec: &Spec) -> Catalog {
        let mut groups: HashMap<&[String], usize> = HashMap::new();
        let mut none_group = 0;
        let mut states = [0usize; 4];
        let n = spec.filters().len();
        let mut counts: Vec<HashMap<&str, usize>> = vec![HashMap::new(); n];
        let mut none = vec![0usize; n];
        for item in items {
            let f = &item.fields;
            if f.group.is_empty() {
                none_group += 1;
            }
            for depth in 1..=f.group.len() {
                *groups.entry(&f.group[..depth]).or_default() += 1;
            }
            states[STATES.iter().position(|s| *s == f.state_type).unwrap_or(3)] += 1;
            for (i, c) in counts.iter_mut().enumerate() {
                match f.declared.get(i).filter(|v| !v.is_empty()) {
                    Some(values) => values.iter().for_each(|v| *c.entry(v.as_str()).or_default() += 1),
                    None => none[i] += 1,
                }
            }
        }
        let mut named: Vec<Entry<Vec<String>>> = groups.into_iter().map(|(p, c)| entry(p.to_vec(), group_label(p), c)).collect();
        named.sort_by(|a, b| a.lower.cmp(&b.lower).then_with(|| a.label.cmp(&b.label)));
        named.truncate(MAX_LISTED);
        if none_group > 0 {
            named.push(entry(Vec::new(), NO_GROUP.to_string(), none_group));
        }
        let declared = counts
            .into_iter()
            .enumerate()
            .map(|(i, c)| {
                let mut list: Vec<Entry<Option<String>>> = c.into_iter().map(|(v, n)| entry(Some(v.to_string()), v.to_string(), n)).collect();
                list.sort_by(|a, b| a.lower.cmp(&b.lower).then_with(|| a.label.cmp(&b.label)));
                list.truncate(MAX_LISTED);
                if spec.filters()[i].via.is_some() && none[i] > 0 {
                    list.insert(0, entry(None, "None".to_string(), none[i]));
                }
                list
            })
            .collect();
        Catalog { groups: named, states, declared }
    }
}

/// The day number of a text `2026-01-05` (a real date in the years 1 to 9999).
pub fn parse_day(text: &str) -> Option<i64> {
    let days = crate::time::parse_ymd(text)?;
    let (y, _, _) = civil_from_days(days);
    ((1..=9999).contains(&y) && days >= days_from_civil(1, 1, 1)).then_some(days)
}
