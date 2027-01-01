//! The keys of the views (EXT-571, UX-002). The wiring step fills [`ListKeys`] from the key
//! settings; the views take their keys from it and show them beside what does the same.

use super::typed_ahead::{self, Held};
use crate::i18n::tr;
use crate::keys::Chord;
use eframe::egui::{Event, InputState, Key, Modifiers};
use std::collections::BTreeMap;

/// Something a key does in the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Act {
    Up,
    Down,
    First,
    Last,
    PageUp,
    PageDown,
    Fold,
    Unfold,
    PrevSection,
    NextSection,
    Open,
    Filter,
    NextPane,
    PrevPane,
    Back,
    Refresh,
    OpenPage,
    Account,
    Lists,
    Tick,
    SetAmount,
    AddLine,
    Undo,
    Waiting,
}

impl Act {
    pub const ALL: [Act; 24] = [
        Act::Up,
        Act::Down,
        Act::First,
        Act::Last,
        Act::PageUp,
        Act::PageDown,
        Act::Fold,
        Act::Unfold,
        Act::PrevSection,
        Act::NextSection,
        Act::Open,
        Act::Filter,
        Act::NextPane,
        Act::PrevPane,
        Act::Back,
        Act::Refresh,
        Act::OpenPage,
        Act::Account,
        Act::Lists,
        Act::Tick,
        Act::SetAmount,
        Act::AddLine,
        Act::Undo,
        Act::Waiting,
    ];

    /// The id of the action in the key settings.
    pub fn id(self) -> &'static str {
        match self {
            Act::Up => "shared_lists.up",
            Act::Down => "shared_lists.down",
            Act::First => "shared_lists.first",
            Act::Last => "shared_lists.last",
            Act::PageUp => "shared_lists.page_up",
            Act::PageDown => "shared_lists.page_down",
            Act::Fold => "shared_lists.fold",
            Act::Unfold => "shared_lists.unfold",
            Act::PrevSection => "shared_lists.previous_section",
            Act::NextSection => "shared_lists.next_section",
            Act::Open => "shared_lists.open",
            Act::Filter => "shared_lists.filter",
            Act::NextPane => "shared_lists.next_pane",
            Act::PrevPane => "shared_lists.previous_pane",
            Act::Back => "shared_lists.back",
            Act::Refresh => "shared_lists.refresh",
            Act::OpenPage => "shared_lists.open_page",
            Act::Account => "shared_lists.account",
            Act::Lists => "shared_lists.lists",
            Act::Tick => "shared_lists.tick",
            Act::SetAmount => "shared_lists.amount",
            Act::AddLine => "shared_lists.add",
            Act::Undo => "shared_lists.undo",
            Act::Waiting => "shared_lists.waiting",
        }
    }

    /// The words for the action.
    pub fn words(self) -> String {
        match self {
            Act::Up => tr("shared-lists-act-up"),
            Act::Down => tr("shared-lists-act-down"),
            Act::First => tr("shared-lists-act-first"),
            Act::Last => tr("shared-lists-act-last"),
            Act::PageUp => tr("shared-lists-act-page-up"),
            Act::PageDown => tr("shared-lists-act-page-down"),
            Act::Fold => tr("shared-lists-act-fold"),
            Act::Unfold => tr("shared-lists-act-unfold"),
            Act::PrevSection => tr("shared-lists-act-previous-section"),
            Act::NextSection => tr("shared-lists-act-next-section"),
            Act::Open => tr("shared-lists-act-open"),
            Act::Filter => tr("shared-lists-act-filter"),
            Act::NextPane => tr("shared-lists-act-next-pane"),
            Act::PrevPane => tr("shared-lists-act-previous-pane"),
            Act::Back => tr("shared-lists-act-back"),
            Act::Refresh => tr("shared-lists-act-refresh"),
            Act::OpenPage => tr("shared-lists-act-open-page"),
            Act::Account => tr("shared-lists-act-account"),
            Act::Lists => tr("shared-lists-act-lists"),
            Act::Tick => tr("shared-lists-act-tick"),
            Act::SetAmount => tr("shared-lists-act-amount"),
            Act::AddLine => tr("shared-lists-act-add"),
            Act::Undo => tr("shared-lists-act-undo"),
            Act::Waiting => tr("shared-lists-act-waiting"),
        }
    }

    /// The keys an action has until the person changes them; `vim` adds `j` and `k`.
    pub fn defaults(self, vim: bool) -> Vec<Chord> {
        let bare = |key| Chord::new(Modifiers::NONE, key);
        let with = |mods, key| Chord::new(mods, key);
        let mut out = match self {
            Act::Up => vec![bare(Key::ArrowUp)],
            Act::Down => vec![bare(Key::ArrowDown)],
            Act::First => vec![bare(Key::Home)],
            Act::Last => vec![bare(Key::End)],
            Act::PageUp => vec![bare(Key::PageUp)],
            Act::PageDown => vec![bare(Key::PageDown)],
            Act::Fold => vec![bare(Key::ArrowLeft)],
            Act::Unfold => vec![bare(Key::ArrowRight)],
            Act::PrevSection => vec![with(Modifiers::COMMAND, Key::ArrowUp)],
            Act::NextSection => vec![with(Modifiers::COMMAND, Key::ArrowDown)],
            Act::Open => vec![bare(Key::Enter)],
            Act::Filter => vec![bare(Key::Slash)],
            Act::NextPane => vec![bare(Key::Tab)],
            Act::PrevPane => vec![with(Modifiers::SHIFT, Key::Tab)],
            Act::Back => vec![bare(Key::Escape)],
            Act::Refresh => vec![bare(Key::F5)],
            Act::OpenPage => vec![bare(Key::O)],
            Act::Account => vec![with(Modifiers::SHIFT, Key::A)],
            Act::Lists => vec![bare(Key::L)],
            Act::Tick => vec![bare(Key::Space)],
            Act::SetAmount => vec![bare(Key::E)],
            Act::AddLine => vec![bare(Key::A)],
            Act::Undo => vec![with(Modifiers::COMMAND, Key::Z)],
            Act::Waiting => vec![bare(Key::W)],
        };
        match self {
            Act::Up if vim => out.push(bare(Key::K)),
            Act::Down if vim => out.push(bare(Key::J)),
            _ => {}
        }
        out
    }
}

/// The keys in force.
#[derive(Clone, Debug)]
pub struct ListKeys {
    chords: BTreeMap<Act, Vec<Chord>>,
}

impl ListKeys {
    pub fn defaults(vim: bool) -> ListKeys {
        ListKeys { chords: Act::ALL.iter().map(|a| (*a, a.defaults(vim))).collect() }
    }

    /// The keys of one action as the key settings have them; none leaves it without a key.
    pub fn set(&mut self, act: Act, chords: Vec<Chord>) {
        self.chords.insert(act, chords);
    }

    fn of(&self, act: Act) -> &[Chord] {
        self.chords.get(&act).map_or(&[], Vec::as_slice)
    }

    /// The keys of `act` as the person reads them.
    pub fn hint(&self, act: Act) -> Option<String> {
        let all: Vec<String> = self.of(act).iter().map(|c| c.display()).collect();
        (!all.is_empty()).then(|| all.join(" / "))
    }

    /// `words` with the key of `act` behind them, for a button.
    pub fn labelled(&self, words: &str, act: Act) -> String {
        match self.hint(act) {
            Some(keys) => format!("{words} ({keys})"),
            None => words.to_string(),
        }
    }

    /// Takes every press the views would read out of this frame's input and keeps them with the order they
    /// came in, so that the window reads none of them before the view is drawn. While the filter box is
    /// typed in, only the keys that leave it are taken.
    pub fn hold(&self, input: &mut InputState, filtering: bool) -> Held {
        let leave = [Act::Back, Act::NextPane, Act::PrevPane, Act::Open];
        Held::take(input, |i| self.take_next(i, |a| !filtering || leave.contains(&a)).is_some())
    }

    /// The first press in this frame of a key of an act that `wanted` allows, with its place in the input.
    pub fn next_press(&self, events: &[Event], wanted: impl Fn(Act) -> bool) -> Option<(usize, Act, Chord)> {
        let chords: Vec<(Act, Chord)> = Act::ALL.into_iter().filter(|a| wanted(*a)).flat_map(|a| self.of(a).iter().map(move |c| (a, *c))).collect();
        typed_ahead::first_press(events, &chords)
    }

    /// Takes that press out of this frame's input, with the character it typed. Gives where it was, so that what was
    /// typed before it can be told from what came after. Presses are taken one at a time, in the order typed.
    pub fn take_next(&self, input: &mut InputState, wanted: impl Fn(Act) -> bool) -> Option<(usize, Act)> {
        let (at, act, chord) = self.next_press(&input.events, wanted)?;
        typed_ahead::take_press(&mut input.events, at, chord);
        Some((at, act))
    }
}
