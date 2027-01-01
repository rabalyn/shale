//! What the preview of "Update shapes" lists (SHAPE-017, SHAPE-119): a line for each device that differs from its shape or cannot be
//! compared with it, with what is ticked and chosen. Plain data: it knows the catalogue and the board, no file format and no view.

use crate::shapes::board::{Area, Device, Handle};
use crate::shapes::board_file::{Edit, Measure, PlacedShape};
use crate::shapes::update::{new_touches, plan, Choice, Difference, FileDevice, Now, Plan, Stays, Step};
use crate::shapes::{lookup, Catalogue, Origin, Set, Shape};
use std::collections::HashMap;

/// The choice a device starts with: everything of the newer shape.
const ALL_OF_IT: Choice = Choice { picture: true, new_ports: true };

/// Why a device cannot be updated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// no library has its shape
    Missing,
    /// its library is switched off
    Off,
    /// its label names no library, and more than one has a shape of that id
    Ambiguous,
    /// its parts cannot be read
    NoParts,
    Stays(Stays),
}

/// A device that can be updated.
#[derive(Debug)]
pub struct Offered {
    pub shape: PlacedShape,
    pub file: FileDevice,
    pub plan: Plan,
    pub choice: Choice,
    pub ticked: bool,
    /// the devices its box newly touches, by name, as ticked now
    pub touches: Vec<String>,
    /// its box grows over the edge of its frame
    pub leaves_frame: bool,
}

#[derive(Debug)]
pub enum State {
    /// boxed: most of the size of a line
    Offered(Box<Offered>),
    Cannot(Why),
    /// nothing would be written, but ports of the device are no longer in the shape
    Gone(Vec<String>),
}

#[derive(Debug)]
pub struct Line {
    pub handle: Handle,
    /// what a person sees on the device, without that the name of its shape
    pub name: String,
    /// the box of the device on the page
    area: Area,
    pub state: State,
}

#[derive(Debug, Default)]
pub struct List {
    /// the stamp of the board the list was made from
    pub on: u64,
    /// offered first, those with gone ports before the others; then what cannot be updated or keeps its parts
    pub lines: Vec<Line>,
    /// the names and boxes of the devices of the page that have no line: a grown box may reach them
    others: Vec<(String, Area)>,
}

/// The shapes a person can use now.
pub struct Sources<'a> {
    pub catalogue: &'a Catalogue,
    /// the keys of the libraries switched off
    pub off: &'a [String],
    pub key_of: fn(&Set) -> String,
}

/// The set and the shape a device names. Of several, those of switched-off libraries are left out when another is left.
fn find<'a>(from: &Sources<'a>, origin: Option<&Origin>, id: &str) -> Result<(&'a Set, &'a Shape), Why> {
    let mut found: Vec<&Shape> = vec![];
    for set in from.catalogue.sets.iter().filter(|s| origin.is_none_or(|w| *w == s.origin)) {
        if let Some(shape) = lookup(from.catalogue, &set.origin, id).filter(|shape| !found.iter().any(|f| std::ptr::eq(*f, *shape))) {
            found.push(shape);
        }
    }
    if found.is_empty() {
        return Err(Why::Missing);
    }
    let holds = |shape: &Shape, set: &Set| set.families.iter().flat_map(|f| &f.shapes).any(|s| std::ptr::eq(s, shape));
    let on: Vec<(&Set, &Shape)> = found.into_iter().filter_map(|shape| from.catalogue.sets.iter().find(|set| holds(shape, set)).map(|set| (set, shape))).filter(|(set, _)| !from.off.contains(&(from.key_of)(set))).collect();
    match on[..] {
        [] => Err(Why::Off),
        [one] => Ok(one),
        _ => Err(Why::Ambiguous),
    }
}

/// The line of one device; its name and box instead when it is as its shape says.
fn line(from: &Sources, device: &Device, file: Option<FileDevice>, measure: &Measure) -> Result<Line, (String, Area)> {
    let found = find(from, device.shape.origin.as_ref(), &device.shape.shape);
    let shape_name = found.as_ref().map_or(device.shape.shape.as_str(), |(_, s)| s.name.as_str());
    let name = device.name.clone().unwrap_or_else(|| shape_name.to_string());
    let state = match (found, file) {
        (Err(why), _) => State::Cannot(why),
        (_, None) => State::Cannot(Why::NoParts),
        (Ok((set, shape)), Some(file)) => {
            let shape = PlacedShape::of(set, shape, device.shape.article.clone());
            match planned(&shape, &file, ALL_OF_IT, measure) {
                Err(why) => State::Cannot(Why::Stays(why)),
                // a device with nothing to write is listed only for the ports it has and its shape has not
                Ok(plan) if plan.is_empty() && gone(&plan).is_empty() => return Err((name, device.area)),
                Ok(plan) if plan.is_empty() => State::Gone(gone(&plan)),
                Ok(plan) => State::Offered(Box::new(Offered { ticked: !file.locked, shape, file, plan, choice: ALL_OF_IT, touches: vec![], leaves_frame: false })),
            }
        }
    };
    Ok(Line { handle: device.handle.clone(), name, area: device.area, state })
}

impl State {
    fn order(&self) -> u8 {
        match self {
            State::Offered(o) if !gone(&o.plan).is_empty() => 0,
            State::Offered(_) => 1,
            State::Gone(_) => 2,
            State::Cannot(_) => 3,
        }
    }
}

fn planned(shape: &PlacedShape, file: &FileDevice, choice: Choice, measure: &Measure) -> Result<Plan, Stays> {
    #[cfg(test)]
    cost::PLANS.set(cost::PLANS.get() + 1);
    plan(file, &Now { shape: &shape.shape, version: &shape.version, maker: shape.maker.as_deref(), maker_url: shape.maker_url.as_deref(), measure }, choice)
}

/// The names of the ports the shape no longer has.
pub fn gone(plan: &Plan) -> Vec<String> {
    plan.differences.iter().filter_map(|d| if let Difference::PortGone(name) = d { Some(name.clone()) } else { None }).collect()
}

impl List {
    /// The list of the devices `asked`, each with what the file holds of it; `rest` are the other devices of the page.
    pub fn build(from: &Sources, on: u64, asked: Vec<(&Device, Option<FileDevice>)>, rest: &[&Device], measure: &Measure) -> List {
        let mut others: Vec<(String, Area)> = rest.iter().map(|d| (d.name.clone().unwrap_or_else(|| d.shape.shape.clone()), d.area)).collect();
        let mut lines = vec![];
        for (device, file) in asked {
            match line(from, device, file, measure) {
                Ok(line) => lines.push(line),
                Err(as_it_is) => others.push(as_it_is),
            }
        }
        lines.sort_by_key(|l: &Line| l.state.order());
        let mut list = List { on, lines, others };
        list.touch();
        list
    }

    pub fn offered(&self) -> impl Iterator<Item = &Offered> {
        self.lines.iter().filter_map(|l| if let State::Offered(o) = &l.state { Some(&**o) } else { None })
    }

    fn offered_mut(&mut self, at: usize) -> Option<&mut Offered> {
        match self.lines.get_mut(at).map(|l| &mut l.state) {
            Some(State::Offered(o)) => Some(o),
            _ => None,
        }
    }

    pub fn ticked(&self) -> usize {
        self.offered().filter(|o| o.ticked && !o.plan.is_empty()).count()
    }

    pub fn tick(&mut self, at: usize, ticked: bool) {
        if let Some(o) = self.offered_mut(at) {
            o.ticked = ticked;
        }
        self.touch();
    }

    /// Ticks all that are not locked; all of them ticked, none.
    pub fn tick_all(&mut self) {
        let want = self.offered().any(|o| !o.file.locked && !o.ticked);
        for at in 0..self.lines.len() {
            if let Some(o) = self.offered_mut(at).filter(|o| !o.file.locked || !want) {
                o.ticked = want;
            }
        }
        self.touch();
    }

    /// Plans a device again with another choice.
    pub fn choose(&mut self, at: usize, choice: Choice, measure: &Measure) {
        self.replan(at, choice, measure);
        self.touch();
    }

    fn replan(&mut self, at: usize, choice: Choice, measure: &Measure) {
        let Some(o) = self.offered_mut(at) else { return };
        match planned(&o.shape, &o.file, choice, measure) {
            Ok(plan) => (o.plan, o.choice) = (plan, choice),
            Err(why) => self.lines[at].state = State::Cannot(Why::Stays(why)),
        }
    }

    /// Takes over what was ticked and chosen for the same devices in an older list: only a device with another choice is planned
    /// again, and what the boxes touch is worked out once.
    pub fn keep(&mut self, old: &List, measure: &Measure) {
        let before: HashMap<&str, (Choice, bool)> = old.lines.iter().filter_map(|l| if let State::Offered(o) = &l.state { Some((l.handle.raw(), (o.choice, o.ticked))) } else { None }).collect();
        for at in 0..self.lines.len() {
            let Some(&(choice, ticked)) = before.get(self.lines[at].handle.raw()) else { continue };
            if self.offered_mut(at).is_some_and(|o| o.choice != choice) {
                self.replan(at, choice, measure);
            }
            if let Some(o) = self.offered_mut(at) {
                o.ticked = ticked;
            }
        }
        self.touch();
    }

    /// The updates of the ticked devices.
    pub fn edits(&self) -> Vec<Edit> {
        let offered = self.lines.iter().filter_map(|l| if let State::Offered(o) = &l.state { Some((&l.handle, o)) } else { None });
        offered.filter(|(_, o)| o.ticked && !o.plan.is_empty()).map(|(h, o)| Edit::Update { device: h.clone(), shape: o.shape.clone(), choice: o.choice }).collect()
    }

    /// What each box newly touches, each other device judged as it will be after the step (SHAPE-117).
    fn touch(&mut self) {
        let kept = self.others.iter().map(|(name, area)| (name.as_str(), Step { was: *area, will: *area }));
        let all: Vec<(&str, Step)> = self.lines.iter().map(|l| (l.name.as_str(), step_of(l))).chain(kept).collect();
        let steps: Vec<Step> = all.iter().map(|(_, step)| *step).collect();
        let mut found = vec![];
        for (at, line) in self.lines.iter().enumerate() {
            let State::Offered(o) = &line.state else { continue };
            let (mut touches, mut leaves) = (vec![], false);
            // a box that stays as it was touches nothing new and leaves no frame
            if steps[at].was == steps[at].will {
                found.push((at, touches, leaves));
                continue;
            }
            let mut rest = steps.clone();
            let mine = rest.remove(at);
            #[cfg(test)]
            cost::COMPARED.set(cost::COMPARED.get() + rest.len());
            for difference in new_touches(mine, &rest, o.file.frame.map(|f| moved(f, o.file.at))) {
                match difference {
                    // the places of `rest` are those of `all` without this one
                    Difference::Touches(t) => touches = t.into_iter().map(|i| all[i + usize::from(i >= at)].0.to_string()).collect(),
                    Difference::LeavesFrame => leaves = true,
                    _ => {}
                }
            }
            found.push((at, touches, leaves));
        }
        for (at, touches, leaves) in found {
            if let Some(o) = self.offered_mut(at) {
                (o.touches, o.leaves_frame) = (touches, leaves);
            }
        }
    }
}

fn moved(a: Area, by: [f64; 2]) -> Area {
    Area { x: (f64::from(a.x) + by[0]) as f32, y: (f64::from(a.y) + by[1]) as f32, ..a }
}

/// The box of a line's device before and after the step.
fn step_of(line: &Line) -> Step {
    let will = match &line.state {
        State::Offered(o) if o.ticked => o.plan.body.map(|b| moved(b, o.file.at)),
        _ => None,
    };
    Step { was: line.area, will: will.unwrap_or(line.area) }
}

/// What making a list costs, counted by the tests (SHAPE-119).
#[cfg(test)]
pub mod cost {
    use std::cell::Cell;
    thread_local! {
        /// the devices planned
        pub static PLANS: Cell<usize> = const { Cell::new(0) };
        /// the devices a grown box was compared with
        pub static COMPARED: Cell<usize> = const { Cell::new(0) };
    }
}
