//! The match and the order of the list (PAL-003): the text matches the label and the group as the quick switcher
//! matches names (the letters in order, case ignored, a better run scores higher, [`crate::markdown::fuzzy_score`]).

use super::{Item, RECENT_SHOWN};
use crate::markdown::fuzzy_score;

/// The score of `text` for a command: the best of its label, its group and the two together (so `git commit` finds
/// the command "Commit" of the group "Git"), or of the words `also` that are never shown; none when no letters match.
pub fn score(text: &str, label: &str, group: &str, also: &str) -> Option<i32> {
    let also = (!also.is_empty()).then(|| fuzzy_score(text, also)).flatten();
    [fuzzy_score(text, label), fuzzy_score(text, group), fuzzy_score(text, &format!("{group} {label}")), also].into_iter().flatten().max()
}

/// The names of `names` that match `text`, as their places, best first, then in their order (a choice step,
/// a folder step: no recent list).
pub fn filter(text: &str, names: &[String]) -> Vec<usize> {
    let mut hits: Vec<(i32, usize)> = names.iter().enumerate().filter_map(|(i, n)| fuzzy_score(text, n).map(|s| (s, i))).collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits.into_iter().map(|(_, i)| i).collect()
}

/// The list for `text`. With an empty text the recently used commands come first, newest first (up to
/// [`RECENT_SHOWN`]), then the rest by group and label; with a text the score decides and a recent command wins a tie.
pub fn order(items: Vec<Item>, text: &str) -> Vec<Item> {
    let by_name = |a: &Item, b: &Item| a.group.to_lowercase().cmp(&b.group.to_lowercase()).then(a.label.to_lowercase().cmp(&b.label.to_lowercase())).then(a.id.cmp(&b.id));
    if text.trim().is_empty() {
        let (mut recent, mut rest): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|i| i.recent.is_some_and(|r| r < RECENT_SHOWN));
        recent.sort_by_key(|i| i.recent);
        rest.sort_by(by_name);
        recent.extend(rest);
        return recent;
    }
    let mut scored: Vec<(i32, Item)> = items.into_iter().filter_map(|i| score(text, &i.label, &i.group, &i.also).map(|s| (s, i))).collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.recent.unwrap_or(usize::MAX).cmp(&b.1.recent.unwrap_or(usize::MAX))).then_with(|| by_name(&a.1, &b.1)));
    scored.into_iter().map(|(_, i)| i).collect()
}

/// The place of the first line of the next group after `sel` (a group is a run of lines of one group), or `sel` at the
/// last group: no wrap (PAL-009).
pub fn next_group(items: &[Item], sel: usize) -> usize {
    let Some(here) = items.get(sel) else { return sel };
    items.iter().enumerate().skip(sel + 1).find(|(_, i)| i.group != here.group).map_or(sel, |(i, _)| i)
}

/// The place of the first line of the group before the one of `sel`, or `sel` in the first group: no wrap (PAL-009).
pub fn prev_group(items: &[Item], sel: usize) -> usize {
    let Some(here) = items.get(sel) else { return sel };
    let start = (0..=sel).rev().take_while(|&i| items[i].group == here.group).last().unwrap_or(sel);
    if start == 0 {
        return sel;
    }
    let group = &items[start - 1].group;
    (0..start).rev().take_while(|&i| items[i].group == *group).last().unwrap_or(start - 1)
}
