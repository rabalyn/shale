//! The coloured cables of an open drawing (DRAW-051, DRAW-056): which lines are cables, handed to `shapes` as plain data, the colour
//! the painter and the export show for a line, and the hues the legend names. A way of looking: the elements, the file and the undo
//! steps are not touched. (A child module of `drawing`.)

use super::*;
use crate::draw_editor::{group_name, LineColouring};
use crate::shapes::board_file::BoardFile;
use crate::shapes::{assign_cable_colours, cable_group, cable_palette, group_at, hue_places, CableLine, HueGroup, PortPlace, Side, HUE_DEFAULTS, OWN_PLACES};
use std::cell::OnceCell;
use std::collections::HashMap;

/// The switch of one open view. The colours themselves are in [`Scene::cable_colours`].
#[derive(Default)]
pub(super) struct Switch {
    pub(super) on: bool,
    /// one hue per kind of wiring rather than each cable its own colour; kept while the switch is off
    by_kind: bool,
    /// the base colour of each hue, handed in; none for those of the shape library
    hues: Option<[[u8; 3]; 9]>,
    /// the colours worked out from `hues`, made when first needed and again only when the base colours change
    palette: OnceCell<Vec<[[u8; 3]; 2]>>,
    /// the view has its first way of colouring
    begun: bool,
    /// the person chose here, and the window has not yet noted it
    chosen: bool,
    /// the hues the cables of the drawing are shown in
    in_use: Vec<HueGroup>,
    /// the drawing the colours were looked at for
    stamp: Option<u64>,
    /// every colour given since the switch went on, so that a cable that comes back by undo has its own again
    kept: HashMap<String, usize>,
    /// how often colours were assigned
    #[cfg(test)]
    assigned: usize,
}

impl Switch {
    fn palette(&self) -> &[[[u8; 3]; 2]] {
        self.palette.get_or_init(|| cable_palette(&self.hues.unwrap_or(HUE_DEFAULTS)))
    }
}

/// The colour a line is shown in: that of its canvas in `cable`, else its own.
pub(super) fn line_colour(e: &Element, dark: bool, cable: Option<[[u8; 3]; 2]>) -> Option<Color32> {
    let shown = match cable.map(|c| c[usize::from(dark)]) {
        Some([r, g, b]) => Some(Color32::from_rgb(r, g, b)),
        None => parse_color(&e.stroke_color).map(|c| if dark { dark_variant(c) } else { c }),
    };
    shown.map(|c| with_opacity(c, e.opacity))
}

/// The side of `body` that `at` is nearest to; of two equally near: top, right, bottom, left.
fn side_of(body: Rect, at: Pos2) -> Side {
    let sides = [(Side::Top, at.y - body.top()), (Side::Right, body.right() - at.x), (Side::Bottom, body.bottom() - at.y), (Side::Left, at.x - body.left())];
    sides.into_iter().min_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).map_or(Side::Top, |s| s.0)
}

impl DrawingDoc {
    /// Turns the last way of colouring on or off.
    pub(crate) fn toggle_cable_colours(&mut self) {
        let to = if self.cables.on { LineColouring::Off } else { self.last_way() };
        self.set_cable_colouring(to);
    }

    fn last_way(&self) -> LineColouring {
        if self.cables.by_kind {
            LineColouring::ByKind
        } else {
            LineColouring::Own
        }
    }

    pub(crate) fn cable_colouring(&self) -> LineColouring {
        if self.cables.on {
            self.last_way()
        } else {
            LineColouring::Off
        }
    }

    /// The person's choice for this view; the window notes it (see [`Self::take_cable_choice`]).
    pub(crate) fn set_cable_colouring(&mut self, to: LineColouring) {
        if to == self.cable_colouring() {
            return;
        }
        self.begin_cables_with(to != LineColouring::Off, if to == LineColouring::Off { self.cables.by_kind } else { to == LineColouring::ByKind });
        self.cables.chosen = true;
    }

    /// What the settings say, handed in with every frame: how a drawing that is opened begins, taken once, and the base colour of
    /// each hue, which shows at once and gives no cable another shade.
    pub(crate) fn cable_settings(&mut self, on: bool, by_kind: bool, hues: [[u8; 3]; 9]) {
        if !self.cables.begun {
            self.begin_cables_with(on, by_kind);
        }
        if self.cables.hues != Some(hues) {
            self.cables.hues = Some(hues);
            self.cables.palette = OnceCell::new();
            self.cables.stamp = None;
        }
    }

    fn begin_cables_with(&mut self, on: bool, by_kind: bool) {
        self.cables.begun = true;
        (self.cables.on, self.cables.by_kind) = (on, by_kind);
        // off and on again, or the other way, assigns all anew
        self.cables.stamp = None;
        self.cables.kept.clear();
        self.cables.in_use.clear();
        self.scene.cable_colours.clear();
    }

    /// Whether the colouring is on and whether it goes by kind, when the person chose since this was last asked.
    pub(crate) fn take_cable_choice(&mut self) -> Option<(bool, bool)> {
        std::mem::take(&mut self.cables.chosen).then_some((self.cables.on, self.cables.by_kind))
    }

    /// The hues in use with their names, for the legend; none unless the cables are coloured by kind.
    pub(super) fn cable_legend(&self, dark: bool) -> Vec<(Color32, String)> {
        if !(self.cables.on && self.cables.by_kind) {
            return Vec::new();
        }
        let palette = self.cables.palette();
        let row = |group: &HueGroup| {
            let [r, g, b] = palette[hue_places(*group).start + 1][usize::from(dark)];
            (Color32::from_rgb(r, g, b), group_name(*group))
        };
        self.cables.in_use.iter().map(row).collect()
    }

    /// Gives new cables a colour, when the drawing is another one than last looked at; not while something is dragged.
    pub(super) fn refresh_cable_colours(&mut self) {
        if !self.cables.on || self.gesture_running() {
            return;
        }
        let stamp = self.stamp();
        if self.cables.stamp == Some(stamp) {
            return;
        }
        self.cables.stamp = Some(stamp);
        let lines = self.cable_lines();
        // a cable that is new, or whose kind is another, gets a colour
        let new = lines.iter().any(|c| self.cables.kept.get(&c.id).is_none_or(|n| !c.places.contains(n)));
        if new {
            #[cfg(test)]
            {
                self.cables.assigned += 1;
            }
            // (only the cables there are count as users of a colour)
            let found = assign_cable_colours(&lines, &self.cables.kept).of;
            self.cables.kept.extend(found);
        }
        // what is no cable now, or got a colour by hand, shows its own; its place in `kept` stays
        let shown = lines.iter().filter_map(|c| self.cables.kept.get(&c.id).map(|n| (c.id.clone(), *n)));
        let shown: Vec<(String, usize)> = shown.collect();
        let mut in_use: Vec<HueGroup> = shown.iter().filter_map(|(_, n)| group_at(*n)).collect();
        in_use.sort_unstable();
        in_use.dedup();
        self.cables.in_use = in_use;
        let palette = self.cables.palette();
        self.scene.cable_colours = shown.into_iter().filter_map(|(id, n)| Some((id, *palette.get(n)?))).collect();
    }

    /// The lines and arrows with an end on a port whose colour nobody set by hand.
    fn cable_lines(&self) -> Vec<CableLine> {
        let places = self.port_places();
        let own = Style::default().stroke;
        let kinds = if self.cables.by_kind { self.port_kinds() } else { HashMap::new() };
        let cable = |e: &Element| {
            let bound = ["startBinding", "endBinding"].map(|key| binding_of(e, key));
            let ends = [0, 1].map(|n| bound[n].as_ref().and_then(|b| places.get(b.0.as_str()).copied()));
            let of_end = |n: usize| bound[n].as_ref().and_then(|b| kinds.get(b.0.as_str()).copied());
            let shades = if self.cables.by_kind { hue_places(cable_group([of_end(0), of_end(1)])) } else { OWN_PLACES };
            ends.iter().any(Option::is_some).then(|| CableLine { id: e.id.clone(), ends, path: linear_points(e).iter().map(|p| [p.x, p.y]).collect(), places: shades })
        };
        self.scene.shown().filter(|e| matches!(e.kind.as_str(), "line" | "arrow") && e.stroke_color == own).filter_map(cable).collect()
    }

    /// The kinds of each port of a device, as its label says them.
    fn port_kinds(&self) -> HashMap<&str, &[String]> {
        let devices = self.reading().board.pages.first().into_iter().flat_map(|page| &page.devices);
        devices.flat_map(|d| &d.ports).map(|p| (p.handle.raw(), p.kinds.as_slice())).collect()
    }

    /// Where each port is: its device, the side of the body it is nearest to and its place among the ports of that side.
    fn port_places(&self) -> HashMap<&str, PortPlace> {
        let ports = &self.devices().ports;
        let mut devices: HashMap<[u32; 4], usize> = HashMap::new();
        // of each side of a device its ports: how far along the side, the id, the side
        type Along<'a> = Vec<(f32, &'a str, Side)>;
        let mut sides: HashMap<(usize, u8), Along> = HashMap::new();
        for e in self.scene.shown() {
            let Some(body) = ports.get(&e.id) else { continue };
            let next = devices.len();
            let device = *devices.entry([body.min.x, body.min.y, body.max.x, body.max.y].map(f32::to_bits)).or_insert(next);
            let at = e.bounds().center();
            let side = side_of(*body, at);
            let along = if matches!(side, Side::Left | Side::Right) { at.y } else { at.x };
            sides.entry((device, side as u8)).or_default().push((along, e.id.as_str(), side));
        }
        let mut places = HashMap::new();
        for ((device, _), mut found) in sides {
            found.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(b.1)));
            places.extend(found.into_iter().enumerate().map(|(index, (_, id, side))| (id, PortPlace { device, side, index })));
        }
        places
    }
}

#[cfg(test)]
#[path = "cable_colours_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "cable_hues_tests.rs"]
pub(crate) mod hues_tests;
