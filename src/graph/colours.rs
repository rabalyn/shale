//! The colours of the graph (LINK-051 to LINK-053, #1132, #1066): a **colour mode** for each view, **Off**, **Type** (each note filled with the colour
//! of its note type) or **Age** (each note by the time between its date and the one of the note the person is looking at), with a small legend, the
//! colour of a type beside its switch in the filter, and the tooltip of a note in the age mode.
//!
//! Everything is worked out in [`GraphView::recolour`], once when the graph is built, when the mode, the colours or the colour scheme change and, in
//! the age mode, when the selected note changes: never per frame. A frame only reads the fill of a node ([`GraphView::node_fill`]).
//!
//! A person's colour (PPL-018) is not part of these fills: it is in front of them in every mode, also Off (`graph/people.rs`). So a legend row
//! (a type, a step of the scale) can have no dot of its own left in the graph when every node it counts is a person with a colour.

use super::{GraphClick, GraphView};
use crate::note_types::colours::{TypeColour, MIN_CONTRAST};
use crate::note_types::OTHER;
use crate::theme::Palette;
use crate::themes::{lift_all, mix};
use crate::vault::GraphNode;
use eframe::egui::{self, Align2, Color32, FontId, Painter, Rect, Ui};
use std::collections::HashMap;

/// How the notes are filled (LINK-051): the view's own, part of its look, saved in its file and not copied by Pull and Push.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Off,
    Type,
    Age,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Off, Mode::Type, Mode::Age];

    /// The name the view's file keeps.
    pub fn name(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Type => "type",
            Mode::Age => "age",
        }
    }

    /// The mode of a name of a file; one this version does not know is **Off**.
    pub fn from_name(name: &str) -> Mode {
        Mode::ALL.into_iter().find(|m| m.name() == name).unwrap_or_default()
    }

    pub fn label(self) -> String {
        match self {
            Mode::Off => crate::i18n::tr("graph-colours-off"),
            Mode::Type => crate::i18n::tr("graph-colours-type"),
            Mode::Age => crate::i18n::tr("graph-colours-age"),
        }
    }
}

pub(super) const MORE: &str = "⋯";

// ------------------------------------------------------------------------------------------------ age

/// How far a note's day is from the one the ages are counted from: the steps of the scale (LINK-052).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Same,
    Week,
    Month,
    Quarter,
    Year,
    Older,
}

/// One step of the diverging scale: how far, and on which side (`after`: the note is newer than the one the ages are counted from).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgeStep {
    pub reach: Reach,
    pub after: bool,
}

const fn step(reach: Reach, after: bool) -> AgeStep {
    AgeStep { reach, after }
}

impl AgeStep {
    /// The eleven steps from the oldest to the newest: more than a year before … the same day … more than a year after.
    pub const ALL: [AgeStep; 11] = [
        step(Reach::Older, false),
        step(Reach::Year, false),
        step(Reach::Quarter, false),
        step(Reach::Month, false),
        step(Reach::Week, false),
        step(Reach::Same, false),
        step(Reach::Week, true),
        step(Reach::Month, true),
        step(Reach::Quarter, true),
        step(Reach::Year, true),
        step(Reach::Older, true),
    ];

    /// The place in [`AgeStep::ALL`].
    pub fn index(self) -> usize {
        AgeStep::ALL.iter().position(|s| *s == self).unwrap_or(5)
    }

    /// What the legend says: “More than a year before”, “Same day”.
    pub fn label(self) -> String {
        use crate::i18n::tr;
        match (self.reach, self.after) {
            (Reach::Same, _) => tr("graph-age-same"),
            (Reach::Week, false) => tr("graph-age-week-before"),
            (Reach::Week, true) => tr("graph-age-week-after"),
            (Reach::Month, false) => tr("graph-age-month-before"),
            (Reach::Month, true) => tr("graph-age-month-after"),
            (Reach::Quarter, false) => tr("graph-age-quarter-before"),
            (Reach::Quarter, true) => tr("graph-age-quarter-after"),
            (Reach::Year, false) => tr("graph-age-year-before"),
            (Reach::Year, true) => tr("graph-age-year-after"),
            (Reach::Older, false) => tr("graph-age-older-before"),
            (Reach::Older, true) => tr("graph-age-older-after"),
        }
    }
}

/// The step of a note made on day `note` when the ages are counted from day `base` (day numbers, as `GraphNode::day`): the same day, up to a
/// week (1 to 7 days), a month (to 31), a quarter (to 92), a year (to 366), older; before or after (LINK-052).
pub fn age_step(note: i64, base: i64) -> AgeStep {
    let d = note - base;
    let reach = match d.unsigned_abs() {
        0 => Reach::Same,
        1..=7 => Reach::Week,
        8..=31 => Reach::Month,
        32..=92 => Reach::Quarter,
        93..=366 => Reach::Year,
        _ => Reach::Older,
    };
    step(reach, d > 0)
}

/// How long `days` are, in the words of a tooltip: “5 days”, “3 weeks”, “2 months”, “2 years”.
pub fn span_text(days: u64) -> String {
    match days {
        0..=13 => crate::i18n::tr_count("graph-span-days", days as usize),
        14..=55 => crate::i18n::tr_count("graph-span-weeks", (days / 7) as usize),
        56..=547 => crate::i18n::tr_count("graph-span-months", ((days as f64) / 30.44).round() as usize),
        _ => crate::i18n::tr_count("graph-span-years", ((days as f64) / 365.25).round() as usize),
    }
}

/// What the tooltip of a note says before the name of the note the ages are counted from: “3 weeks before”, “2 months after”, “the same day as”.
pub fn age_text(note: i64, base: i64) -> String {
    match note - base {
        0 => crate::i18n::tr("graph-age-same-as"),
        d if d < 0 => crate::i18n::tr_args("graph-age-before", &[("span", &span_text(d.unsigned_abs()))]),
        d => crate::i18n::tr_args("graph-age-after", &[("span", &span_text(d.unsigned_abs()))]),
    }
}

/// The eleven colours of the scale in the colour scheme `p`, in the order of [`AgeStep::ALL`] (LINK-052): older in blue, newer in orange (told
/// apart with the usual kinds of colour blindness), the nearer the stronger and the farther the paler (towards the muted grey of the scheme), the
/// same day in the strong text colour; each lifted until it has [`MIN_CONTRAST`] against the backgrounds, like the colours of the types.
pub fn age_colours(p: &Palette) -> [Color32; 11] {
    let (older, newer, extreme) = if p.dark { (Color32::from_rgb(77, 166, 255), Color32::from_rgb(255, 153, 51), Color32::WHITE) } else { (Color32::from_rgb(17, 82, 173), Color32::from_rgb(196, 92, 0), Color32::BLACK) };
    let grounds = [p.bg_primary, p.bg_secondary];
    let fade = |hue: Color32, reach: Reach| {
        let share = match reach {
            Reach::Same | Reach::Week => 0.0,
            Reach::Month => 0.2,
            Reach::Quarter => 0.35,
            Reach::Year => 0.5,
            Reach::Older => 0.6,
        };
        lift_all(mix(hue, p.muted, share), &grounds, extreme, MIN_CONTRAST)
    };
    AgeStep::ALL.map(|s| match (s.reach, s.after) {
        (Reach::Same, _) => p.text_strong,
        (reach, false) => fade(older, reach),
        (reach, true) => fade(newer, reach),
    })
}

/// The grey of a note without a date.
fn no_date_colour(p: &Palette) -> Color32 {
    lift_all(p.muted, &[p.bg_primary, p.bg_secondary], if p.dark { Color32::WHITE } else { Color32::BLACK }, MIN_CONTRAST)
}

// ------------------------------------------------------------------------------------------------ state

/// One row of the legend: a swatch and a name.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LegendRow {
    pub text: String,
    pub colour: Color32,
    pub dimmed: bool,
}

/// What a view keeps of its colours (LINK-051 to LINK-053). The fills are worked out by [`GraphView::recolour`].
#[derive(Default)]
pub(super) struct Colouring {
    pub mode: Mode,
    /// the colours the person chose for the types, and the colour scheme: what the fills are worked out from
    chosen: Vec<TypeColour>,
    palette: Option<Palette>,
    /// the note the ages are counted from, by key: the open note of the side panel's graph, the note clicked in the graph tab
    selected: Option<String>,
    /// the fill of each node, by its place in the list; empty while the mode is Off
    pub fills: Vec<Color32>,
    /// the colour of each type, for the switches of the filter (the mode Type only)
    types: HashMap<String, Color32>,
    pub legend: Vec<LegendRow>,
    /// the line over the legend (the age mode): “Age, from today”
    pub title: String,
    /// the day and name the ages are counted from
    base: Option<(i64, String)>,
    /// how often the colours were worked out (the tests count it)
    #[cfg(test)]
    pub worked: u32,
}

impl Colouring {
    /// Take the colours the person chose and the colour scheme; whether they differ from the ones the colours were worked out from.
    pub fn set_inputs(&mut self, chosen: &[TypeColour], palette: Palette) -> bool {
        let same = self.chosen == chosen && self.palette == Some(palette);
        if !same {
            self.chosen = chosen.to_vec();
            self.palette = Some(palette);
        }
        !same
    }
}

/// The fill of a node: the colour its type or age gives it (`base`), with the one thing that is worked out for every node: a missing note is
/// paler. The colour of a person (PPL-018, ADR-0070) is **not** worked out here: it wins in every mode, also Off, which has no fills, so
/// `people::node_look` puts it in front of this fill when a node is drawn.
fn fill_of(node: &GraphNode, base: Color32) -> Color32 {
    // a missing note is paler, so it stays told apart from the notes
    if node.rel.is_none() {
        base.gamma_multiply(0.7)
    } else {
        base
    }
}

/// The id of the type of a node among the `types` the registry has: an id it does not have is **Other**.
fn type_key<'a>(types: &HashMap<String, Color32>, n: &'a GraphNode) -> &'a str {
    if types.contains_key(n.ty.as_str()) {
        n.ty.as_str()
    } else {
        OTHER
    }
}

impl GraphView {
    /// The colour mode of the view.
    #[cfg(test)]
    pub(crate) fn colour_mode(&self) -> Mode {
        self.colouring.mode
    }

    /// Fill the notes like this (LINK-051). A change is saved later (LINK-072). Whether it changed.
    pub(crate) fn set_colours(&mut self, mode: Mode) -> bool {
        if self.colouring.mode == mode {
            return false;
        }
        self.colouring.mode = mode;
        self.recolour();
        self.save.changed(crate::scheduler::now());
        true
    }

    /// The note the ages are counted from is this one, by key (none: today); the colours are worked out again when it changed in the age mode.
    /// Whether the colours changed.
    pub(super) fn select(&mut self, key: Option<String>) -> bool {
        if self.colouring.selected == key {
            return false;
        }
        self.colouring.selected = key;
        if self.colouring.mode == Mode::Age {
            self.recolour();
            return true;
        }
        false
    }

    /// The fill of the node `i` in the colour mode on, none while it is Off (LINK-051).
    pub(super) fn node_fill(&self, i: usize) -> Option<Color32> {
        self.colouring.fills.get(i).copied()
    }

    /// The colour of each type, to show beside its switch in the filter: only in the mode Type (LINK-051).
    pub(super) fn type_swatches(&self) -> Option<&HashMap<String, Color32>> {
        (self.colouring.mode == Mode::Type).then_some(&self.colouring.types)
    }

    /// Work out the fill of every node and the legend (LINK-051, LINK-052): once for each build of the graph, change of the mode, the colours
    /// or the colour scheme, and of the selected note in the age mode.
    pub(super) fn recolour(&mut self) {
        #[cfg(test)]
        {
            self.colouring.worked += 1;
        }
        let p = self.colouring.palette.unwrap_or_else(crate::theme::palette);
        // the tag nodes have their own colours in every mode (LINK-069); the notes are the first `note_count` nodes, the fills and the legend are theirs
        self.tag_fills = super::tags::fills(&self.nodes, &p);
        let notes = super::tags::notes(&self.nodes, self.note_count);
        let c = &mut self.colouring;
        c.fills.clear();
        c.legend.clear();
        c.types.clear();
        c.title.clear();
        c.base = None;
        match c.mode {
            Mode::Off => {}
            Mode::Type => {
                c.types = self.types.colours(&c.chosen, &p);
                let other = c.types.get(OTHER).copied().unwrap_or(p.muted);
                c.fills = notes.iter().map(|n| fill_of(n, c.types.get(type_key(&c.types, n)).copied().unwrap_or(other))).collect();
                let present: std::collections::HashSet<&str> = notes.iter().map(|n| type_key(&c.types, n)).collect();
                c.legend = self.types.list().iter().filter(|t| present.contains(t.id.as_str())).map(|t| LegendRow { text: t.name.clone(), colour: c.types.get(&t.id).copied().unwrap_or(other), dimmed: t.dimmed }).collect();
            }
            Mode::Age => {
                let selected = c.selected.as_deref().and_then(|k| self.nodes.iter().find(|n| n.key == k)).and_then(|n| n.day.map(|d| (d, n.label.clone())));
                let (base, name) = selected.unwrap_or_else(|| (crate::time::today(), crate::i18n::tr("graph-age-today")));
                let scale = age_colours(&p);
                let grey = no_date_colour(&p);
                let steps: Vec<Option<usize>> = notes.iter().map(|n| n.day.map(|d| age_step(d, base).index())).collect();
                c.fills = notes.iter().zip(&steps).map(|(n, s)| fill_of(n, s.map_or(grey, |i| scale[i]))).collect();
                for (i, s) in AgeStep::ALL.iter().enumerate() {
                    if steps.contains(&Some(i)) {
                        c.legend.push(LegendRow { text: s.label(), colour: scale[i], dimmed: false });
                    }
                }
                if steps.contains(&None) {
                    c.legend.push(LegendRow { text: crate::i18n::tr("graph-age-no-date"), colour: grey, dimmed: false });
                }
                c.title = format!("{} {name}", crate::i18n::tr("graph-age-title"));
                c.base = Some((base, name));
            }
        }
    }

    /// What the tooltip of the node `i` says in the age mode: “Plan: 3 weeks before today”, “2 months after Kickoff”, “no date” (LINK-052).
    pub(super) fn age_hint(&self, i: usize) -> Option<String> {
        let (base, name) = self.colouring.base.as_ref()?;
        let n = self.nodes.get(i).filter(|n| !super::tags::is_tag(n))?;
        Some(match n.day {
            Some(d) => format!("{}: {} {name}", n.label, age_text(d, *base)),
            None => format!("{}: {}", n.label, crate::i18n::tr("graph-age-no-date")),
        })
    }

    /// The legend, at the lower right of the graph: a swatch and a name for each type in view, or each step of the scale in view. Nothing while
    /// the mode is Off.
    pub(super) fn draw_legend(&self, painter: &Painter, rect: Rect, compact: bool) {
        let c = &self.colouring;
        if c.legend.is_empty() {
            return;
        }
        let p = crate::theme::palette();
        let (size, row) = if compact { (10.0, 14.0) } else { (11.5, 17.0) };
        let font = FontId::proportional(size);
        let mut y = rect.bottom() - 8.0;
        for r in c.legend.iter().take(LEGEND_MAX).rev() {
            let text = if r.dimmed { p.muted } else { p.text };
            painter.circle_filled(egui::pos2(rect.right() - 10.0, y), 4.0, r.colour);
            painter.text(egui::pos2(rect.right() - 20.0, y), Align2::RIGHT_CENTER, &r.text, font.clone(), text);
            y -= row;
        }
        if c.legend.len() > LEGEND_MAX {
            painter.text(egui::pos2(rect.right() - 10.0, y), Align2::RIGHT_CENTER, crate::i18n::tr_args("graph-legend-more", &[("n", &(c.legend.len() - LEGEND_MAX).to_string())]), font.clone(), p.muted);
            y -= row;
        }
        if !c.title.is_empty() {
            painter.text(egui::pos2(rect.right() - 10.0, y), Align2::RIGHT_CENTER, &c.title, font, p.muted);
        }
    }
}

/// The most rows the legend draws; more types in view say how many are left.
const LEGEND_MAX: usize = 12;

// ------------------------------------------------------------------------------------------------ menus

/// One row for each colour mode, the one in use marked (LINK-051): what the menu above the graph and the right-click menu of the side panel show.
pub(super) fn choices(ui: &mut Ui, now: Mode) -> Option<GraphClick> {
    let mut out = None;
    ui.label(egui::RichText::new(crate::i18n::tr("graph-colours")).color(crate::theme::palette().muted));
    for m in Mode::ALL {
        if ui.selectable_label(m == now, m.label()).clicked() {
            out = Some(GraphClick::Colours(m));
        }
    }
    out
}

/// The text of the menu button above the graph: “Colours: Type”.
pub(super) fn button_text(now: Mode) -> String {
    crate::i18n::tr_args("graph-colours-now", &[("mode", now.label().as_str())])
}

/// The three dots at the end of the line above the graph: **Graph settings…** opens Settings on the Graph tab (LINK-053).
pub(super) fn more_button(ui: &mut Ui) -> Option<GraphClick> {
    let mut out = None;
    ui.menu_button(MORE, |ui| out = settings_item(ui)).response.on_hover_text(crate::i18n::tr("graph-more-tip"));
    out
}

/// The entry **Graph settings…**, in the three dots and in the right-click menu of the side panel's graph (LINK-053).
pub(super) fn settings_item(ui: &mut Ui) -> Option<GraphClick> {
    if ui.button(crate::i18n::tr("graph-settings-item")).clicked() {
        ui.close();
        return Some(GraphClick::Settings);
    }
    None
}

/// The label of a type's switch in the filter: with the colour of the type in front of its name while the colours are on, the name dimmed when
/// the type is (LINK-051, LINK-067).
pub(super) fn swatched(ui: &Ui, text: String, swatch: Option<Color32>, text_colour: Option<Color32>) -> egui::WidgetText {
    let Some(dot) = swatch else {
        return match text_colour {
            Some(c) => egui::RichText::new(text).color(c).into(),
            None => text.into(),
        };
    };
    let font = egui::TextStyle::Body.resolve(ui.style());
    let own = text_colour.unwrap_or_else(|| ui.visuals().text_color());
    let mut job = egui::text::LayoutJob::default();
    job.append("● ", 0.0, egui::TextFormat { font_id: font.clone(), color: dot, ..Default::default() });
    job.append(&text, 0.0, egui::TextFormat { font_id: font, color: own, ..Default::default() });
    job.into()
}
