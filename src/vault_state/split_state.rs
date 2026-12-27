//! What the sync's privacy check would hold back stays on this device (SYNC-230 to SYNC-235): the session state of a vault is split
//! into the part that is written to the synced `state.json` and the whole of it, which is kept in `state-private.json` beside it,
//! a file that is never synced. Loading puts the two together again.

use super::{to_bytes, SavedPane, SavedTab, VaultState, Versioned};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The file of this device beside `state.json` (SYNC-230).
pub const PRIVATE_STATE_FILE: &str = "state-private.json";

/// What says that an entry is private. The window answers it from the open vault, by the rules of the sync's check (SYNC-231).
pub trait Privacy {
    /// The sync would hold back the file at `path` (vault-relative, with `/`): it lies in a private folder, has a private type,
    /// or nothing is known of it.
    fn file(&self, path: &str) -> bool;
    /// The text names something the sync's check would hold back.
    fn text(&self, text: &str) -> bool;
    /// The folders below the addons folder are private.
    fn addons(&self) -> bool;
}

/// A check for which nothing is private, for the tests of what a save writes.
#[cfg(test)]
pub struct NothingPrivate;

#[cfg(test)]
impl Privacy for NothingPrivate {
    fn file(&self, _: &str) -> bool {
        false
    }
    fn text(&self, _: &str) -> bool {
        false
    }
    fn addons(&self) -> bool {
        false
    }
}

/// `state-private.json`: what this device had, and what of it went into `state.json`.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct DeviceState {
    pub version: u64,
    /// the whole session state of this device
    pub full: VaultState,
    /// the part of `full` that was written to `state.json`
    pub written: VaultState,
    /// the SHA-256 of `state.json` as it was before that write, empty when there was none: a cut between the two writes leaves it
    pub before: String,
}

impl Versioned for DeviceState {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "private session state of this device";
    fn step(_: &mut Map<String, Value>, _: u64) {}
}

/// The part of `full` that may be synced.
pub fn split(full: &VaultState, p: &dyn Privacy) -> VaultState {
    let mut shared = full.clone();
    split_tabs(&mut shared, full, p);
    split_lists(&mut shared, p);
    split_values(&mut shared, p);
    // the last look: what the sync's check finds in the whole file keeps everything here
    if p.text(&text_of(&shared)) {
        return VaultState { version: full.version, ..VaultState::default() };
    }
    shared
}

fn text_of<T: Serialize>(value: &T) -> String {
    String::from_utf8_lossy(&to_bytes(value)).into_owned()
}

/// A tab with fields this version does not know stays here: nobody can say what they hold.
fn has_unknown(t: &SavedTab) -> bool {
    !t.other.is_empty()
        || t.mail.as_ref().is_some_and(|x| !x.other.is_empty())
        || t.calendar.as_ref().is_some_and(|x| !x.other.is_empty())
        || t.tasks.as_ref().is_some_and(|x| !x.other.is_empty())
        || t.graph.as_ref().is_some_and(|x| !x.other.is_empty())
        || t.unlinked.as_ref().is_some_and(|x| !x.other.is_empty())
}

fn private_tab(t: &SavedTab, p: &dyn Privacy) -> bool {
    has_unknown(t) || t.file.as_deref().is_some_and(|f| p.file(f)) || t.board.as_deref().is_some_and(|f| p.file(f)) || p.text(&text_of(t))
}

/// Which of `len` places is nearest to `at`, the left one of two.
fn nearest(kept: &[usize], at: usize) -> usize {
    kept.iter().enumerate().min_by_key(|(_, &orig)| (orig.abs_diff(at), orig > at)).map_or(0, |(i, _)| i)
}

/// The tabs without the private ones; a pane without tabs is left out; the open tab and the focused pane are the nearest that are left.
fn split_tabs(shared: &mut VaultState, full: &VaultState, p: &dyn Privacy) {
    let mut panes: Vec<SavedPane> = Vec::new();
    let mut from: Vec<usize> = Vec::new();
    for (i, pane) in full.panes.iter().enumerate() {
        let kept: Vec<usize> = (0..pane.tabs.len()).filter(|&k| !private_tab(&pane.tabs[k], p)).collect();
        if kept.is_empty() && !pane.tabs.is_empty() {
            continue;
        }
        let tabs = kept.iter().map(|&k| pane.tabs[k].clone()).collect();
        panes.push(SavedPane { tabs, active: nearest(&kept, pane.active), weight: pane.weight, other: Map::new() });
        from.push(i);
    }
    shared.focused_pane = nearest(&from, full.focused_pane);
    shared.tabs = match panes.first() {
        Some(first) => first.tabs.clone(),
        None if full.panes.is_empty() => full.tabs.iter().filter(|t| !private_tab(t, p)).cloned().collect(),
        None => Vec::new(),
    };
    shared.panes = panes;
}

/// The lists and maps that name notes, tags and filters.
fn split_lists(s: &mut VaultState, p: &dyn Privacy) {
    let named = |path: &str| p.file(path) || p.text(path);
    s.folds.retain(|path, keys| !named(path) && !p.text(&text_of(keys)));
    s.keep_line_ends.retain(|path| !named(path));
    s.keep_encoding.retain(|path| !named(path));
    s.text_charsets.retain(|path, set| !named(path) && !p.text(set));
    s.recent_tags.retain(|tag| !p.text(tag));
    split_views(&mut s.tree_folds, p);
    split_views(&mut s.tree_filters, p);
}

/// The folds or chips of the tree views: a private entry is left out, and a view with nothing left goes with it.
fn split_views(views: &mut BTreeMap<String, Vec<String>>, p: &dyn Privacy) {
    views.retain(|view, list| {
        if p.text(view) {
            return false;
        }
        let had = list.len();
        list.retain(|x| !p.text(x));
        had == 0 || !list.is_empty()
    });
}

/// The single values, and what this version does not know (kept here).
fn split_values(s: &mut VaultState, p: &dyn Privacy) {
    // (both folders are relative to a folder below the addons folder)
    for folder in [&mut s.last_import_folder, &mut s.last_social_folder] {
        if !folder.is_empty() && (p.addons() || p.text(folder)) {
            folder.clear();
        }
    }
    if !s.last_own_folder.is_empty() && (p.file(&s.last_own_folder) || p.text(&s.last_own_folder)) {
        s.last_own_folder.clear();
    }
    for text in [&mut s.latex_export.set, &mut s.latex_export.kind] {
        if !text.is_empty() && p.text(text) {
            text.clear();
        }
    }
    for colour in [&mut s.highlight_colour, &mut s.font_colour] {
        if colour.as_deref().is_some_and(|c| p.text(c)) {
            *colour = None;
        }
    }
    s.other.clear();
}

/// `state.json` is not what this device wrote: another device or an older Shale changed it. What it holds is taken (`theirs`),
/// and the entries that only this device has (in `full` and not in `written`) are put back at their places.
pub fn merge(full: &VaultState, written: &VaultState, theirs: &VaultState) -> VaultState {
    let mut out = theirs.clone();
    merge_tabs(&mut out, full, written);
    merge_lists(&mut out, full, written);
    merge_values(&mut out, full, written);
    out
}

/// The panes of a state; a file from before panes has one, made of its tabs.
fn panes_of(s: &VaultState) -> Vec<SavedPane> {
    if !s.panes.is_empty() || s.tabs.is_empty() {
        return s.panes.clone();
    }
    vec![SavedPane { tabs: s.tabs.clone(), active: s.tabs.len() - 1, ..SavedPane::default() }]
}

fn merge_tabs(out: &mut VaultState, full: &VaultState, written: &VaultState) {
    let shared: Vec<SavedTab> = panes_of(written).into_iter().flat_map(|p| p.tabs).collect();
    let mut panes = panes_of(out);
    for (i, mine) in panes_of(full).iter().enumerate() {
        for (k, tab) in mine.tabs.iter().enumerate() {
            if shared.contains(tab) || panes.iter().any(|p| p.tabs.contains(tab)) {
                continue;
            }
            if panes.len() <= i {
                panes.push(SavedPane { weight: mine.weight, ..SavedPane::default() });
            }
            let at = i.min(panes.len() - 1);
            let pane = &mut panes[at];
            let place = k.min(pane.tabs.len());
            if !pane.tabs.is_empty() && place <= pane.active {
                pane.active += 1;
            }
            pane.tabs.insert(place, tab.clone());
            if k == mine.active {
                pane.active = place;
            }
        }
    }
    out.tabs = panes.first().map(|p| p.tabs.clone()).unwrap_or_default();
    out.panes = panes;
}

fn merge_lists(out: &mut VaultState, full: &VaultState, written: &VaultState) {
    // (a path only this device has: the device's value wins; a path both had: `state.json` wins)
    for (path, keys) in full.folds.iter().filter(|(p, _)| !written.folds.contains_key(*p)) {
        out.folds.insert(path.clone(), keys.clone());
    }
    for (path, set) in full.text_charsets.iter().filter(|(p, _)| !written.text_charsets.contains_key(*p)) {
        out.text_charsets.insert(path.clone(), set.clone());
    }
    add_missing(&mut out.keep_line_ends, &full.keep_line_ends, &written.keep_line_ends);
    add_missing(&mut out.keep_encoding, &full.keep_encoding, &written.keep_encoding);
    for (i, tag) in full.recent_tags.iter().enumerate() {
        if !written.recent_tags.contains(tag) {
            out.recent_tags.retain(|t| t != tag);
            out.recent_tags.insert(i.min(out.recent_tags.len()), tag.clone());
        }
    }
    merge_views(&mut out.tree_folds, &full.tree_folds, &written.tree_folds);
    merge_views(&mut out.tree_filters, &full.tree_filters, &written.tree_filters);
}

fn add_missing(out: &mut Vec<String>, full: &[String], written: &[String]) {
    for x in full.iter().filter(|x| !written.contains(x)) {
        if !out.contains(x) {
            out.push(x.clone());
        }
    }
}

fn merge_views(out: &mut BTreeMap<String, Vec<String>>, full: &BTreeMap<String, Vec<String>>, written: &BTreeMap<String, Vec<String>>) {
    for (view, list) in full {
        let had = written.get(view);
        if had.is_some() && list.iter().all(|x| had.is_some_and(|h| h.contains(x))) {
            continue;
        }
        add_missing(out.entry(view.clone()).or_default(), list, had.map_or(&[], Vec::as_slice));
    }
}

fn merge_values(out: &mut VaultState, full: &VaultState, written: &VaultState) {
    let texts = [
        (&mut out.last_import_folder, &full.last_import_folder, &written.last_import_folder),
        (&mut out.last_social_folder, &full.last_social_folder, &written.last_social_folder),
        (&mut out.last_own_folder, &full.last_own_folder, &written.last_own_folder),
        (&mut out.latex_export.set, &full.latex_export.set, &written.latex_export.set),
        (&mut out.latex_export.kind, &full.latex_export.kind, &written.latex_export.kind),
    ];
    for (o, f, w) in texts {
        if w.is_empty() && !f.is_empty() {
            o.clone_from(f);
        }
    }
    for (o, f, w) in [(&mut out.highlight_colour, &full.highlight_colour, &written.highlight_colour), (&mut out.font_colour, &full.font_colour, &written.font_colour)] {
        if w.is_none() && f.is_some() {
            o.clone_from(f);
        }
    }
    for (key, value) in full.other.iter().filter(|(k, _)| !written.other.contains_key(*k)) {
        out.other.insert(key.clone(), value.clone());
    }
}
