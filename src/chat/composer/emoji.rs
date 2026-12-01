//! Emoji in the input box (CHAT-519 to CHAT-521, #847): the table, the picker and the `:shortcode:` completion.
//!
//! - The table is the crate `emojis` (CHAT-521): Unicode's emoji list with the GitHub gemoji shortcodes.
//! - The search folds case and accents as the room filter does (`rooms::fold`, CHAT-160).
//! - The completion list is the editor's [`ListAssist`](crate::tag_assist::ListAssist) (EDIT-120) over a [`Source`] of
//!   shortcodes.
//! - The recently used emoji are kept in memory for the run and never written to disk (CHAT-519).
//!
//! What goes into the text is the emoji itself: Matrix has no shortcodes in messages (CHAT-520).

use crate::chat::rooms::fold;
use crate::markdown;
use crate::tag_assist::{Candidate, Source};
use crate::theme;
use eframe::egui::{self, Rect};
use emojis::{Emoji, Group, SkinTone};
use std::ops::Range;

/// How many emoji the completion list shows at most (CHAT-520).
pub const MAX_LIST: usize = 8;
/// How many recently used emoji the picker remembers.
const MAX_RECENT: usize = 24;
/// How long a press on an emoji lasts to offer its skin tones (CHAT-519), in seconds.
const LONG_PRESS: f64 = 0.5;

/// Whether the fonts of the app draw this text (else it would show as boxes, CHAT-519).
pub type Draws<'a> = &'a dyn Fn(&str) -> bool;

/// The title of a group of the picker.
pub fn group_title(g: Group) -> &'static str {
    match g {
        Group::SmileysAndEmotion => "Smileys & emotion",
        Group::PeopleAndBody => "People & body",
        Group::AnimalsAndNature => "Animals & nature",
        Group::FoodAndDrink => "Food & drink",
        Group::TravelAndPlaces => "Travel & places",
        Group::Activities => "Activities",
        Group::Objects => "Objects",
        Group::Symbols => "Symbols",
        Group::Flags => "Flags",
    }
}

/// Whether the fonts of the app draw an emoji (CHAT-519): every character of it has a glyph. The variation selector
/// and the joiner of a sequence have none of their own and are not asked for.
pub fn draws_in(ctx: &egui::Context) -> impl Fn(&str) -> bool + '_ {
    move |s: &str| ctx.fonts_mut(|f| s.chars().filter(|c| !matches!(c, '\u{fe0f}' | '\u{200d}')).all(|c| f.has_glyph(&egui::FontId::proportional(14.0), c)))
}

/// The six emoji of the quick row of a message's hover bar (CHAT-537): each is one click on the message.
pub const QUICK: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🎉"];

/// The emoji without its variation selector: a heart with and without it is one reaction for a person.
fn plain(key: &str) -> String {
    key.chars().filter(|c| *c != '\u{fe0f}').collect()
}

/// The key to react with when `wanted` is clicked on a message that has these reactions (CHAT-537): the key of a chip that is
/// already there and means the same, so that a variation selector never makes a second chip.
pub fn key_for(existing: &[crate::chat::Reaction], wanted: &str) -> String {
    existing.iter().find(|r| plain(&r.key) == plain(wanted)).map_or_else(|| wanted.to_string(), |r| r.key.clone())
}

/// An emoji without a skin tone, or in the default one: the others are chosen from it (CHAT-519).
fn is_base(e: &Emoji) -> bool {
    e.skin_tone().is_none_or(|t| t == SkinTone::Default)
}

/// Lower case, no accents, words apart ("Grinning_face" and "grinning face" are one).
fn words(s: &str) -> String {
    fold(s).replace(['_', '-'], " ")
}

/// Every emoji of the picker, grouped as Unicode groups them, those the fonts draw only.
pub fn groups(draws: Draws) -> Vec<(Group, Vec<&'static Emoji>)> {
    Group::iter().map(|g| (g, g.emojis().filter(|e| is_base(e) && draws(e.as_str())).collect::<Vec<_>>())).filter(|(_, v)| !v.is_empty()).collect()
}

/// The emoji whose name or shortcode has `query` in it, ignoring case and accents (CHAT-519); a name or shortcode that
/// starts with it comes first. Only emoji the fonts draw.
pub fn search(query: &str, draws: Draws) -> Vec<&'static Emoji> {
    let q = words(query.trim().trim_matches(':'));
    let mut hits: Vec<(bool, &'static Emoji)> = Vec::new();
    for e in emojis::iter().filter(|e| is_base(e)) {
        let names = std::iter::once(words(e.name())).chain(e.shortcodes().map(words));
        let (mut any, mut prefix) = (false, false);
        for n in names {
            any |= n.contains(&q);
            prefix |= n.starts_with(&q);
        }
        if any && draws(e.as_str()) {
            hits.push((!prefix, e));
        }
    }
    hits.sort_by_key(|(later, _)| *later);
    hits.into_iter().map(|(_, e)| e).collect()
}

/// Whether the byte `at` of `text` is in code: a fenced block, or a span of backticks that is still open (CHAT-520).
fn in_code(text: &str, at: usize) -> bool {
    let before = &text[..at];
    if markdown::fenced_code_lines(before).last().copied().unwrap_or(false) {
        return true;
    }
    let line = &before[before.rfind('\n').map_or(0, |p| p + 1)..];
    line.matches('`').count() % 2 == 1
}

/// Whether a completion may open at byte `at` of `text`: not in code (CHAT-520) and not in the address of a Markdown link.
/// The `:shortcode:` list and the `[[` list (CHAT-540) share this rule.
pub fn open_place(text: &str, at: usize) -> bool {
    if in_code(text, at) {
        return false;
    }
    let before = &text[..at];
    let line = &before[before.rfind('\n').map_or(0, |p| p + 1)..];
    !line.rfind("](").is_some_and(|o| !line[o..].contains(')'))
}

/// Whether a `:` at byte `colon` opens a shortcode: at the start of a line or after a space (so not `10:30`, not the
/// colon of `https://`), and in a place that completion may open ([`open_place`]).
fn opens(text: &str, colon: usize) -> bool {
    text[..colon].chars().next_back().is_none_or(char::is_whitespace) && open_place(text, colon)
}

/// A character a shortcode is made of.
fn is_code_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-')
}

/// The length in bytes of the shortcode characters that end `text`.
fn code_len(text: &str) -> usize {
    text.chars().rev().take_while(|c| is_code_char(*c)).map(char::len_utf8).sum()
}

/// The shortcode being typed at byte `cursor`: where its `:` is and the letters after it. `None` unless there are
/// at least two letters and the colon opens one (CHAT-520).
pub fn query(text: &str, cursor: usize) -> Option<(usize, String)> {
    let before = text.get(..cursor)?;
    let typed = code_len(before);
    let colon = cursor.checked_sub(typed + 1).filter(|c| text.as_bytes()[*c] == b':')?;
    (typed >= 2 && opens(text, colon)).then(|| (colon, text[colon + 1..cursor].to_lowercase()))
}

/// A complete `:name:` right before byte `cursor` whose name is a shortcode: the bytes to replace and the emoji
/// (CHAT-520). It is meant for the moment the closing colon was typed.
pub fn closed(text: &str, cursor: usize) -> Option<(Range<usize>, &'static Emoji)> {
    let before = text.get(..cursor)?.strip_suffix(':')?;
    let colon = before.len().checked_sub(code_len(before) + 1).filter(|c| text.as_bytes()[*c] == b':')?;
    let emoji = emojis::get_by_shortcode(&before[colon + 1..].to_lowercase())?;
    opens(text, colon).then_some((colon..cursor, emoji))
}

/// Replace the complete `:name:` right before byte `cursor` by its emoji: the byte where the cursor goes (CHAT-520).
pub fn replace_closed(text: &mut String, cursor: usize) -> Option<usize> {
    let (range, e) = closed(text, cursor)?;
    let at = range.start + e.as_str().len();
    text.replace_range(range, e.as_str());
    Some(at)
}

/// The shortcodes of the emoji the fonts draw, as a list for [`ListAssist`](crate::tag_assist::ListAssist) (CHAT-520).
pub struct Shortcodes<'a>(pub Draws<'a>);

impl Source for Shortcodes<'_> {
    fn area(&self) -> &'static str {
        "emoji-shortcodes"
    }

    fn query(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        query(text, cursor)
    }

    fn load(&self) -> Vec<Candidate> {
        emojis::iter()
            .filter(|e| is_base(e) && (self.0)(e.as_str()))
            .flat_map(|e| e.shortcodes().map(move |s| Candidate { insert: e.as_str().to_string(), label: format!("{}  :{s}:", e.as_str()), detail: e.name().to_string(), back: 0 }))
            .collect()
    }

    fn rank(&self, query: &str, all: &[Candidate]) -> Vec<Candidate> {
        let q = query.trim_matches(':');
        let code = |c: &Candidate| c.label.split(':').nth(1).unwrap_or_default().to_string();
        let mut hits: Vec<&Candidate> = all.iter().filter(|c| code(c).starts_with(q)).collect();
        hits.sort_by(|a, b| code(a).len().cmp(&code(b).len()).then_with(|| code(a).cmp(&code(b))));
        let mut seen = std::collections::HashSet::new();
        hits.into_iter().filter(|c| seen.insert(c.insert.clone())).take(MAX_LIST).cloned().collect()
    }

    fn colour(&self) -> egui::Color32 {
        theme::palette().text
    }
}

/// The picker's state: what is typed in its search field, the recently used emoji (in memory for the run, CHAT-519)
/// and what is read once.
#[derive(Debug, Default)]
pub struct Picker {
    query: String,
    recent: Vec<&'static Emoji>,
    /// the grouped emoji the fonts draw, read when the picker first opens
    groups: Option<Vec<(Group, Vec<&'static Emoji>)>>,
    /// the search of the query it was made for
    found: Option<(String, Vec<&'static Emoji>)>,
    /// the emoji whose skin tones are offered (right click or a long press)
    tones: Option<&'static Emoji>,
    /// a long press just offered the tones: its release is no click
    swallow: bool,
}

impl Picker {
    /// Remember that `e` was used: it goes first.
    pub fn used(&mut self, e: &'static Emoji) {
        self.recent.retain(|r| *r != e);
        self.recent.insert(0, e);
        self.recent.truncate(MAX_RECENT);
    }

    /// The recently used emoji, the newest first (the tests look at it; the picker draws them from the field).
    #[cfg(test)]
    pub fn recent(&self) -> &[&'static Emoji] {
        &self.recent
    }

    /// The emoji on show: the search of the query, or the recent ones and then every group.
    fn shown(&mut self, draws: Draws) -> Vec<(String, Vec<&'static Emoji>)> {
        let q = self.query.trim().to_string();
        if q.is_empty() {
            let groups = self.groups.get_or_insert_with(|| groups(draws));
            let mut out = Vec::new();
            if !self.recent.is_empty() {
                out.push(("Recently used".to_string(), self.recent.clone()));
            }
            out.extend(groups.iter().map(|(g, v)| (group_title(*g).to_string(), v.clone())));
            out
        } else {
            if self.found.as_ref().is_none_or(|(for_q, _)| *for_q != q) {
                self.found = Some((q.clone(), search(&q, draws)));
            }
            vec![(format!("Found for “{q}”"), self.found.as_ref().map(|(_, v)| v.clone()).unwrap_or_default())]
        }
    }

    /// The popup of the picker under `button` (CHAT-519). It stays open until Esc or a click outside. A click, or Enter
    /// in the search field, chooses an emoji: it is returned and goes first among the recent ones. A right click or a
    /// long press offers the skin tones of an emoji that has them. `rects` collects the controls for the UI tests.
    pub fn show(&mut self, button: &egui::Response, draws: Draws, rects: &mut Vec<(String, Rect)>) -> Option<&'static Emoji> {
        let mut chosen = None;
        egui::Popup::from_toggle_button_response(button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| chosen = self.body(ui, draws, rects));
        chosen
    }

    /// What the picker shows, in a popup or in a menu (CHAT-519, CHAT-537): the search field, the skin tones and the groups.
    /// The chosen emoji is returned and goes first among the recent ones.
    pub fn body(&mut self, ui: &mut egui::Ui, draws: Draws, rects: &mut Vec<(String, Rect)>) -> Option<&'static Emoji> {
        let mut chosen = None;
        ui.set_width(330.0);
        let search = ui.add(egui::TextEdit::singleline(&mut self.query).hint_text("Search by name or shortcode").desired_width(f32::INFINITY));
        rects.push(("emoji-search".into(), search.rect));
        let shown = self.shown(draws);
        // (a single-line field gives up the keyboard on Enter)
        if search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            chosen = shown.iter().find_map(|(_, v)| v.first()).copied();
        }
        if let Some(base) = self.tones {
            ui.horizontal(|ui| {
                ui.label("Skin tone:");
                for tone in base.skin_tones().into_iter().flatten() {
                    let r = ui.button(tone.as_str());
                    rects.push((format!("emoji-tone-{}", tone.skin_tone().map_or(0, |t| t as u8)), r.rect));
                    if r.clicked() {
                        chosen = Some(tone);
                    }
                }
            });
        }
        let mut named = 0;
        egui::ScrollArea::vertical().id_salt("chat-emoji-scroll").max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
            if shown.iter().all(|(_, v)| v.is_empty()) {
                ui.label(egui::RichText::new("No emoji found").color(theme::palette().muted));
            }
            for (title, list) in shown.iter().filter(|(_, v)| !v.is_empty()) {
                ui.label(egui::RichText::new(title).small().color(theme::palette().muted));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
                    for e in list {
                        let r = ui.add(egui::Button::new(egui::RichText::new(e.as_str()).size(20.0)).frame(false)).on_hover_text(e.name());
                        // (the UI tests find the first few by name)
                        if named < 300 {
                            named += 1;
                            rects.push((format!("emoji-{}", e.shortcode().unwrap_or(e.name())), r.rect));
                        }
                        let held = r.is_pointer_button_down_on() && ui.input(|i| i.pointer.press_start_time().is_some_and(|t| i.time - t >= LONG_PRESS));
                        if e.skin_tones().is_some() && (r.secondary_clicked() || held) {
                            self.tones = Some(e);
                            self.swallow = held;
                        } else if r.clicked() && !std::mem::take(&mut self.swallow) {
                            chosen = Some(e);
                        }
                    }
                });
            }
        });
        if let Some(e) = chosen {
            self.used(e);
            self.tones = None;
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::composer::{markdown, take_send_key, SendKey};
    use crate::tag_assist::ListAssist;
    use eframe::egui::{Event, Key, Modifiers, RawInput};

    fn all(_: &str) -> bool {
        true
    }

    // spec: CHAT-521
    #[test]
    fn chat_521_the_table_has_shortcodes_for_the_common_emoji() {
        for (code, emoji) in [
            ("smile", "😄"),
            ("joy", "😂"),
            ("thumbsup", "👍"),
            ("+1", "👍"),
            ("heart", "❤️"),
            ("tada", "🎉"),
            ("fire", "🔥"),
            ("rocket", "🚀"),
            ("eyes", "👀"),
            ("wave", "👋"),
            ("pray", "🙏"),
            ("100", "💯"),
            ("warning", "⚠️"),
            ("white_check_mark", "✅"),
            ("point_right", "👉"),
            ("coffee", "☕"),
        ] {
            assert_eq!(emojis::get_by_shortcode(code).map(Emoji::as_str), Some(emoji), ":{code}:");
        }
        // every group of Unicode is there and the table is big
        assert_eq!(Group::iter().count(), 9);
        assert!(emojis::iter().count() > 1800 && Group::iter().all(|g| g.emojis().next().is_some()));
        // the groups of the picker hold the emoji without a skin tone (the tones are chosen from them)
        let grouped = groups(&all);
        assert_eq!(grouped.len(), 9);
        assert!(grouped.iter().flat_map(|(_, v)| v).all(|e| is_base(e)));
        assert!(grouped.iter().flat_map(|(_, v)| v).any(|e| e.skin_tones().is_some()), "👍 has skin tones");
    }

    // spec: CHAT-519
    #[test]
    fn chat_519_the_picker_finds_by_name_and_shortcode_and_offers_only_emoji_the_fonts_draw() {
        let find = |q: &str| search(q, &all).iter().map(|e| e.as_str()).collect::<Vec<_>>();
        // by name, by shortcode, ignoring case and accents, and a prefix first
        assert!(find("grinning face").contains(&"😀"));
        assert!(find("GRINNING").contains(&"😀") && find("grínning").contains(&"😀"));
        assert_eq!(find("thumbsup").first(), Some(&"👍"));
        assert_eq!(find(":tada:").first(), Some(&"🎉"));
        assert!(find("white check").contains(&"✅"), "a shortcode's underscore is a space");
        assert!(find("no such emoji at all").is_empty());
        assert_eq!(find("  ").len(), find("").len(), "a blank search is everything");
        // a skin tone is chosen from the emoji, not listed
        assert!(search("thumbs", &all).iter().all(|e| is_base(e)));
        // only what the fonts draw
        let no_smile = |s: &str| s != "😀";
        assert!(!search("grinning face", &no_smile).iter().any(|e| e.as_str() == "😀") && search("grinning face", &no_smile).iter().any(|e| e.as_str() == "😃"));
        let no_flags = |s: &str| emojis::get(s).is_none_or(|e| e.group() != Group::Flags);
        assert!(groups(&no_flags).iter().all(|(g, _)| *g != Group::Flags) && groups(&all).iter().any(|(g, _)| *g == Group::Flags));
        // the fonts of the app draw the common emoji and not what no font has
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let draws = draws_in(ui.ctx());
            assert!(draws("😀") && draws("❤️") && draws("a"), "the default fonts have the common emoji");
            assert!(!draws("\u{10ffff}"), "a character without a glyph is not drawn");
        });
        out.textures_delta.clear();
        // the recently used come first, once, newest first, and the list has an end
        let mut p = Picker::default();
        let (a, b) = (emojis::get("😀").unwrap(), emojis::get("🎉").unwrap());
        p.used(a);
        p.used(b);
        p.used(a);
        assert_eq!(p.recent(), [a, b]);
        for e in emojis::iter().take(100) {
            p.used(e);
        }
        assert_eq!(p.recent().len(), MAX_RECENT);
        assert_eq!(p.recent()[0], emojis::iter().nth(99).unwrap());
    }

    // spec: CHAT-520
    #[test]
    fn chat_520_a_complete_shortcode_is_replaced_and_the_text_has_the_emoji() {
        let mut text = String::from("well done :tada:");
        let len = text.len();
        let at = replace_closed(&mut text, len);
        assert_eq!((text.as_str(), at), ("well done 🎉", Some("well done 🎉".len())));
        // the emoji, not the shortcode, goes into the body and the HTML
        let sent = markdown::convert(&text).unwrap();
        assert_eq!(sent.body, "well done 🎉");
        assert!(sent.html.is_none_or(|h| !h.contains("tada")));
        // upper case is the same name; the start of a line is a start
        let mut t = String::from(":SMILE:");
        assert_eq!(replace_closed(&mut t, 7), Some("😄".len()));
        assert_eq!(t, "😄");
        // what is not a shortcode, or does not start one, stays
        for (text, cursor) in [(":nosuchcode:", 12), ("a:smile:", 8), ("10:30:", 6), ("`:smile:", 8), ("```\n:smile:", 11), (":smile", 6), ("::", 2), ("[a](http://x :smile:", 20)] {
            let mut t = text.to_string();
            assert_eq!(replace_closed(&mut t, cursor), None, "{text:?}");
            assert_eq!(t, text);
        }
        // only the shortcode right before the cursor is looked at
        let mut mid = String::from(":smile: and :tada:");
        assert_eq!(replace_closed(&mut mid, 7), Some("😄".len()));
        assert_eq!(mid, "😄 and :tada:");
    }

    /// A text box with the completion list of its own, to type into frame by frame.
    struct Rig {
        ctx: egui::Context,
        assist: ListAssist,
        text: String,
        id: egui::Id,
        sent: bool,
    }

    impl Rig {
        fn new() -> Rig {
            Rig { ctx: egui::Context::default(), assist: ListAssist::default(), text: String::new(), id: egui::Id::unique("rig"), sent: false }
        }

        fn frame(&mut self, events: Vec<Event>) {
            let Rig { ctx, assist, text, id, sent } = self;
            let mut out = ctx.run_ui(RawInput { events, ..Default::default() }, |ui| {
                crate::overlay::begin_frame(ui.ctx());
                ui.memory_mut(|m| m.request_focus(*id));
                assist.take_keys(ui, id.with("list"));
                // the key that sends comes after the list, as in the box (Enter sends in this rig)
                *sent |= ui.input_mut(|i| take_send_key(&mut i.events, SendKey::Enter, &mut false));
                let filter = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
                let output = egui::TextEdit::multiline(text).id(*id).event_filter(filter).show(ui);
                assist.after(ui, *id, text, &Shortcodes(&all), &output, true);
            });
            out.textures_delta.clear();
        }

        fn key(&mut self, key: Key) {
            for pressed in [true, false] {
                self.frame(vec![Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Modifiers::NONE }]);
            }
        }

        /// Type `text` into the box and let the list open.
        fn type_text(&mut self, text: &str) {
            self.frame(vec![]);
            self.frame(vec![Event::Text(text.into())]);
            self.frame(vec![]);
        }
    }

    /// The second emoji the list offers for `typed`.
    fn second(typed: &str) -> String {
        let source = Shortcodes(&all);
        source.rank(typed, &source.load())[1].insert.clone()
    }

    // spec: CHAT-520
    #[test]
    fn chat_520_a_shortcode_completes_by_tab_and_enter_and_not_in_code_or_urls_or_times() {
        let q = |text: &str| query(text, text.len());
        // two letters after a colon that starts a word
        assert_eq!(q(":sm"), Some((0, "sm".into())));
        assert_eq!(q("hi :SMi"), Some((3, "smi".into())));
        assert_eq!(q("line\n:ta"), Some((5, "ta".into())));
        assert_eq!(q(":s"), None, "one letter is not enough");
        // a time, a smiley, a URL, a colon inside a word
        for text in ["10:30", "at 10:30 ok", ":-)", ":D", "see https://example.org", "a:sm", "http://a.b/:sm", "(:sm", "x :", ": sm"] {
            assert_eq!(q(text), None, "{text:?}");
        }
        // not in code: a span that is open, a fenced block, the address of a link
        for text in ["`:sm", "x `y` `:sm", "```\n:sm", "```rust\nlet a = 1;\n:sm", "[a](http://x :sm"] {
            assert_eq!(q(text), None, "{text:?}");
        }
        for text in ["`x` :sm", "```\nx\n```\n:sm", "[a](http://x) :sm"] {
            assert!(q(text).is_some(), "{text:?}");
        }
        // up to eight, the shortest shortcode first, one line for an emoji
        let source = Shortcodes(&all);
        let ranked = source.rank("sm", &source.load());
        assert_eq!(ranked.len(), MAX_LIST);
        assert!(ranked.iter().all(|c| c.label.contains(":sm")) && ranked[0].insert == "😄", "{ranked:?}");
        assert!(ranked.windows(2).all(|w| w[0].insert != w[1].insert));
        assert!(source.rank("zzzzqq", &source.load()).is_empty());
        // Tab takes the first one: the emoji replaces what was typed
        let mut rig = Rig::new();
        rig.type_text("go :smil");
        assert!(rig.assist.is_open() && rig.text == "go :smil", "{:?}", rig.text);
        rig.key(Key::Tab);
        assert_eq!(rig.text, "go 😄");
        // Enter takes one too, a chosen one (Down), and does not send although it is the sending key
        let mut rig = Rig::new();
        rig.type_text(":smil");
        rig.key(Key::ArrowDown);
        rig.key(Key::Enter);
        assert!(!rig.sent, "the Enter that took an emoji is no send");
        assert_eq!(rig.text, second("smil"), "the second of the list");
        assert!(!rig.assist.is_open());
        // with no list open Enter sends
        rig.key(Key::Enter);
        assert!(rig.sent);
        // Esc closes the list and leaves the text
        let mut rig = Rig::new();
        rig.type_text(":smil");
        assert!(rig.assist.is_open());
        rig.key(Key::Escape);
        assert!(!rig.assist.is_open() && rig.text == ":smil");
        // nothing opens inside code
        let mut rig = Rig::new();
        rig.type_text("`:smil");
        assert!(!rig.assist.is_open());
    }
}
