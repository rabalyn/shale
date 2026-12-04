//! `[[` completion in the input box (CHAT-540, #874): typing `[[` lists the notes and files of the vault as the notes
//! editor does, and a pick writes the link, which then becomes a chip (CHAT-524).
//!
//! - The list **is the editor's** ([`note_items`](crate::link_assist::note_items), the `[[` list of `link_assist.rs`), drawn by
//!   the editor's [`ListAssist`](crate::tag_assist::ListAssist) like the `:shortcode:` list (CHAT-520); this file only says
//!   where it may open and which entries stay out.
//! - Which entries stay out is [`attach::offered`], the test that resolving a link makes (CHAT-527), so the list offers
//!   nothing that the chip would refuse.
//! - A box that takes no file (CHAT-523: a thread's, one with a reply strip or an edit) offers notes only, as plain links.

use super::attach::{self, Offer};
use super::emoji;
use crate::link_assist::{link_query, note_items};
use crate::markdown::byte_to_char;
use crate::tag_assist::{Candidate, Source};
use crate::theme;
use crate::vault::Vault;
use eframe::egui;

/// What the entry of a box that takes no file says beside its name.
const PLAIN: &str = "plain link, no file";

/// The link being typed at byte `cursor`: where the name after its `[[` starts, and what is typed. `None` where no
/// completion opens: in code or in the address of a link (the rule of the `:shortcode:` list, CHAT-520), in a `[[p `
/// people link or a heading link (`#`), whose lists are the editor's own.
pub fn query(text: &str, cursor: usize) -> Option<(usize, String)> {
    let (start, typed) = link_query(text, byte_to_char(text, cursor))?;
    (!typed.contains('#') && !typed.starts_with("p ") && emoji::open_place(text, start - 2)).then_some((start, typed))
}

/// The `[[` list of a box: the vault it reads (none open: no list, the chips say so) and what the box takes.
pub struct Names<'a> {
    pub vault: Option<&'a Vault>,
    pub offer: Offer,
}

impl Source for Names<'_> {
    fn area(&self) -> &'static str {
        "link-names"
    }

    fn query(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        self.vault?;
        query(text, cursor)
    }

    fn load(&self) -> Vec<Candidate> {
        // (the editor's list ranks the vault on every query; there is nothing to read once)
        vec![]
    }

    fn rank(&self, query: &str, _all: &[Candidate]) -> Vec<Candidate> {
        let Some(vault) = self.vault else { return vec![] };
        let detail = if self.offer == Offer::Notes { PLAIN } else { "" };
        note_items(vault, query, false, &|link| attach::offered(vault, link, self.offer)).into_iter().map(|(label, link)| Candidate { insert: format!("{link}]]"), label, detail: detail.to_string(), back: 0 }).collect()
    }

    fn colour(&self) -> egui::Color32 {
        theme::palette().text
    }

    fn tail(&self, text: &str, cursor: usize) -> usize {
        if text[cursor..].starts_with("]]") {
            2
        } else {
            0
        }
    }
}
