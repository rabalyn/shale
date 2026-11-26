//! The palettes of the formula builder (EDIT-147): the symbols and functions that the parser knows,
//! sorted into tabs by what they are, so that a symbol added to the parser appears in the dialog
//! without a change here.

use crate::math::parse::{Class, BIG_OPERATORS, CAPITALS, FUNCTIONS, GREEK, SYMBOLS};
use std::sync::OnceLock;

/// The size of the em of a tile's picture, in points.
pub const TILE_SIZE: f32 = 18.0;

/// A tab of the palettes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Relations,
    Operators,
    Arrows,
    Greek,
    Other,
}

impl Tab {
    pub const ALL: [Tab; 5] = [Tab::Relations, Tab::Operators, Tab::Arrows, Tab::Greek, Tab::Other];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Relations => "Relations",
            Tab::Operators => "Operators",
            Tab::Arrows => "Arrows",
            Tab::Greek => "Greek",
            Tab::Other => "Other",
        }
    }
}

/// A command of the palettes: its TeX (`\alpha`) and the tab it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub tex: String,
    pub tab: Tab,
}

/// Whether `c` is in a block of arrows.
fn is_arrow(c: char) -> bool {
    matches!(c, '\u{2190}'..='\u{21ff}' | '\u{27f0}'..='\u{27ff}' | '\u{2900}'..='\u{297f}')
}

/// The tab of a symbol of the parser's table: arrows are relations that are drawn as arrows, binary operators are
/// operators, and what is neither (ordinary symbols, delimiters, punctuation) is *Other*.
pub fn tab_of(c: char, class: Class) -> Tab {
    match class {
        Class::Rel if is_arrow(c) => Tab::Arrows,
        Class::Rel => Tab::Relations,
        Class::Bin => Tab::Operators,
        _ => Tab::Other,
    }
}

/// Every command of the parser's tables with its tab, whether Shale can typeset it or not: the symbols by their class,
/// the Greek letters, the big operators and the named functions.
pub fn entries() -> Vec<Entry> {
    let command = |name: &str, tab| Entry { tex: format!("\\{name}"), tab };
    let mut out: Vec<Entry> = Vec::new();
    out.extend(GREEK.iter().map(|(n, _)| command(n, Tab::Greek)));
    out.extend(CAPITALS.iter().map(|(n, _)| command(n, Tab::Greek)));
    out.extend(SYMBOLS.iter().map(|(n, c, k)| command(n, tab_of(*c, *k))));
    out.extend(BIG_OPERATORS.iter().map(|(n, ..)| command(n, Tab::Operators)));
    out.extend(FUNCTIONS.iter().map(|n| command(n, Tab::Operators)));
    out
}

/// The commands the dialog offers: those of [`entries`] that typeset (EDIT-147), in the order of the tables.
pub fn offered() -> &'static [Entry] {
    static OFFERED: OnceLock<Vec<Entry>> = OnceLock::new();
    OFFERED.get_or_init(|| keep_typeset(entries()))
}

/// The entries that typeset: one that does not is not offered.
pub fn keep_typeset(entries: Vec<Entry>) -> Vec<Entry> {
    entries.into_iter().filter(|e| crate::math::typeset(&e.tex, TILE_SIZE, false).is_ok()).collect()
}

/// The commands of one tab.
pub fn of_tab(tab: Tab) -> impl Iterator<Item = &'static Entry> {
    offered().iter().filter(move |e| e.tab == tab)
}
