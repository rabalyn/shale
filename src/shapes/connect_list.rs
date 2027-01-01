//! The order of the lists that connect by keyboard (DRAW-071): the ports of one device, and the places a connection from one of them
//! can go to, with whether they fit by the rules of [`fit`]. It works on the plain data of a board, so it knows no editor and no file
//! format (ADR-0090). Nothing is guessed: a port of which nothing is known is neither fitting nor not.

use super::board::{Area, BoardPort, Device, End, Page};
use super::fit::{self, plugs_fit, Fit, Plug, Why};
use std::collections::{HashMap, HashSet};

/// How many characters of a name are shown.
const NAME: usize = 40;

/// One line of plain text, no longer than a name is shown.
pub fn words(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut short: String = line.chars().filter(|c| !c.is_control()).take(NAME + 1).collect();
    if short.chars().count() > NAME {
        short.pop();
        short.push('…');
    }
    short
}

/// The text a person sees on a device, else the name of its shape.
pub fn device_name(device: &Device) -> String {
    words(device.name.as_deref().unwrap_or_else(|| device.shape.shape.rsplit('/').next().unwrap_or_default()))
}

/// The name of a port, else its id.
pub fn port_name(port: &BoardPort) -> String {
    words(port.label.as_deref().unwrap_or(&port.id.port))
}

/// A port of a device of a page, by their places in it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct At {
    pub device: usize,
    pub port: usize,
}

/// The ports that have a cable.
fn used(page: &Page) -> HashSet<At> {
    let at = |end: &End| match end {
        End::Port { device, port } => Some(At { device: *device, port: *port }),
        _ => None,
    };
    page.cables.iter().flat_map(|c| [at(&c.from), at(&c.to)]).flatten().collect()
}

/// The ports of one device and whether each has a cable: the free ones first, each in the device's own order.
pub fn ports_of(page: &Page, device: usize) -> Vec<(usize, bool)> {
    let Some(ports) = page.devices.get(device).map(|d| &d.ports) else { return Vec::new() };
    let used = used(page);
    let mut rows: Vec<(usize, bool)> = (0..ports.len()).map(|port| (port, used.contains(&At { device, port }))).collect();
    rows.sort_by_key(|&(_, used)| used);
    rows
}

/// Where a connection can go.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Goal {
    Port(At),
    /// a device without ports
    Device(usize),
    /// a shape that is no device, by its place in the list that was handed in
    Plain(usize),
}

/// What the rules say about a goal.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Verdict {
    Fits(Fit),
    /// nothing is known to judge by
    Unknown,
    Not(Why),
}

impl Verdict {
    /// Fitting first, what is not known next, then the rest.
    fn class(&self) -> u8 {
        match self {
            Verdict::Fits(_) => 0,
            Verdict::Unknown => 1,
            Verdict::Not(_) => 2,
        }
    }

    /// Among fitting ones the direct before the adapter (SHAPE-032).
    fn fit(&self) -> Option<&Fit> {
        match self {
            Verdict::Fits(fit) => Some(fit),
            _ => None,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Ranked {
    pub goal: Goal,
    /// whether the port has a cable
    pub used: bool,
    pub verdict: Verdict,
}

/// The plug of a port on a board; none when no kind of it is known.
fn plug(port: &BoardPort) -> Option<Plug<'_>> {
    let kinds: Vec<(&str, Option<&str>)> = port.kinds.iter().map(String::as_str).filter(|k| fit::offered(k)).map(|k| (k, None)).collect();
    (!kinds.is_empty()).then_some(Plug { dir: port.dir, kinds, protocol: port.protocol.as_deref() })
}

fn judged(from: Option<&Plug>, to: &BoardPort) -> Verdict {
    let (Some(from), Some(to)) = (from, plug(to)) else { return Verdict::Unknown };
    match plugs_fit(from, &to) {
        Ok(fit) => Verdict::Fits(fit),
        Err(why) => Verdict::Not(why),
    }
}

/// Every goal but `skip`, in the order of the list: fitting and free, fitting and used, what is not known, what does not fit; within
/// each the free ones first, in reading order of the devices and in each device's own order of ports. `from` is the port the
/// connection starts at, if it starts at one; `plain` are the boxes of the shapes that are no devices.
pub fn goals(page: &Page, from: Option<At>, skip: Option<Goal>, plain: &[Area]) -> Vec<Ranked> {
    let used = used(page);
    let start = from.and_then(|at| page.devices.get(at.device)?.ports.get(at.port)).and_then(plug);
    let mut found: Vec<(Ranked, Area, usize)> = Vec::new();
    for (device, d) in page.devices.iter().enumerate() {
        if d.ports.is_empty() {
            found.push((Ranked { goal: Goal::Device(device), used: false, verdict: Verdict::Unknown }, d.area, 0));
        }
        for (port, p) in d.ports.iter().enumerate() {
            let at = At { device, port };
            found.push((Ranked { goal: Goal::Port(at), used: used.contains(&at), verdict: judged(start.as_ref(), p) }, d.area, port));
        }
    }
    found.extend(plain.iter().enumerate().map(|(n, &area)| (Ranked { goal: Goal::Plain(n), used: false, verdict: Verdict::Unknown }, area, 0)));
    found.retain(|(r, ..)| Some(r.goal) != skip);
    // (the sort keeps what is equal in the order of the file)
    found.sort_by(|(a, at_a, port_a), (b, at_b, port_b)| (a.verdict.class(), a.used, a.verdict.fit()).cmp(&(b.verdict.class(), b.used, b.verdict.fit())).then(reading(*at_a, *at_b)).then(port_a.cmp(port_b)));
    found.into_iter().map(|(r, ..)| r).collect()
}

/// Top to bottom, then left to right.
fn reading(a: Area, b: Area) -> std::cmp::Ordering {
    a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
}

/// For rows that have the same name, which of how many each is, in reading order of where they are; none for a name of its own.
pub fn tell_apart(rows: &[(&str, Area)]) -> Vec<Option<(usize, usize)>> {
    let mut alike: HashMap<&str, Vec<usize>> = HashMap::new();
    for (row, (name, _)) in rows.iter().enumerate() {
        alike.entry(*name).or_default().push(row);
    }
    let mut told = vec![None; rows.len()];
    for mut group in alike.into_values().filter(|g| g.len() > 1) {
        group.sort_by(|&a, &b| reading(rows[a].1, rows[b].1).then(a.cmp(&b)));
        for (n, &row) in group.iter().enumerate() {
            told[row] = Some((n + 1, group.len()));
        }
    }
    told
}

#[cfg(test)]
#[path = "connect_list_tests.rs"]
mod tests;
