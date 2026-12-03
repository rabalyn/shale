//! The keyboard layouts of the keymap view (KEY-064, rabalyn/shale#896). A shortcut is bound to the
//! **logical** key (the letter or sign the key types, `keys::Chord::key`), the picture draws
//! **positions**: so each layout is a table that says which character a position types, plain, with
//! Shift and with AltGr, and `Layout::place` finds the position (and the way to type it) of a logical key.
//! The positions are named by the key of the US keyboard that sits there (`Key::Q` is the position of
//! the key right of Tab, which types `A` on AZERTY). The web page gets the tables from here
//! (`export.rs`), it has none of its own.

use eframe::egui::Key;
use std::sync::OnceLock;

/// The place of the key left of Z on an ISO keyboard (`<` on most): the keymap has no real key for it,
/// so a key of egui that no keyboard has stands for it.
pub const ISO_EXTRA: Key = Key::F35;

/// The positions a layout has a table row for, in the order of the cells of the tables.
pub const POSITIONS: [Key; 48] = [
    Key::Backtick,
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
    Key::Num0,
    Key::Minus,
    Key::Equals,
    Key::Q,
    Key::W,
    Key::E,
    Key::R,
    Key::T,
    Key::Y,
    Key::U,
    Key::I,
    Key::O,
    Key::P,
    Key::OpenBracket,
    Key::CloseBracket,
    Key::A,
    Key::S,
    Key::D,
    Key::F,
    Key::G,
    Key::H,
    Key::J,
    Key::K,
    Key::L,
    Key::Semicolon,
    Key::Quote,
    Key::Backslash,
    Key::Z,
    Key::X,
    Key::C,
    Key::V,
    Key::B,
    Key::N,
    Key::M,
    Key::Comma,
    Key::Period,
    Key::Slash,
    ISO_EXTRA,
];

/// The character a logical key types, for the keys that type one (letters, digits, signs).
pub fn char_of(key: Key) -> Option<char> {
    Some(match key {
        Key::Backtick => '`',
        Key::Minus => '-',
        Key::Equals => '=',
        Key::Plus => '+',
        Key::OpenBracket => '[',
        Key::CloseBracket => ']',
        Key::Backslash => '\\',
        Key::Semicolon => ';',
        Key::Quote => '\'',
        Key::Comma => ',',
        Key::Period => '.',
        Key::Slash => '/',
        Key::Colon => ':',
        Key::Pipe => '|',
        Key::Questionmark => '?',
        Key::Exclamationmark => '!',
        Key::OpenCurlyBracket => '{',
        Key::CloseCurlyBracket => '}',
        k => {
            let name = k.name();
            let mut it = name.chars();
            match (it.next(), it.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase(),
                _ => return None,
            }
        }
    })
}

/// How a character is typed on a position.
#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Reach {
    /// The key alone.
    Plain,
    /// With Shift.
    Shift,
    /// With AltGr (Option on a Mac).
    AltGr,
    /// With AltGr and Shift (Option+Shift on a Mac, KEY-070).
    AltGrShift,
}

impl Reach {
    /// Does typing it hold Shift: the chord of a shortcut on such a key has Shift added.
    pub fn adds_shift(self) -> bool {
        matches!(self, Reach::Shift | Reach::AltGrShift)
    }
}

/// The position of a logical key on a layout and how it is typed there.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Placed {
    pub pos: Key,
    pub reach: Reach,
    /// The character is a dead key there (it waits for the next key, so the key is typed and then Space).
    pub dead: bool,
}

/// What one position types: plain, with Shift, with AltGr, with AltGr and Shift (only the Mac tables have the last).
/// `None`: nothing of the keymap.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Slot {
    pub plain: Option<char>,
    pub shift: Option<char>,
    pub altgr: Option<char>,
    pub altgr_shift: Option<char>,
}

impl Slot {
    /// The cells of the tables: one character is a letter or a sign whose Shift is its capital (`q`),
    /// two are plain and Shift (`1!`), three add AltGr (`7/{`), four add AltGr with Shift (`7/|\`), `∅` is nothing.
    fn parse(cell: &str) -> Slot {
        let c: Vec<Option<char>> = cell.chars().map(|c| (c != '∅').then_some(c)).collect();
        match c.len() {
            1 => Slot { plain: c[0], shift: c[0].map(|p| p.to_uppercase().next().unwrap_or(p)).filter(|s| Some(*s) != c[0]), altgr: None, altgr_shift: None },
            2 => Slot { plain: c[0], shift: c[1], altgr: None, altgr_shift: None },
            3 => Slot { plain: c[0], shift: c[1], altgr: c[2], altgr_shift: None },
            _ => Slot { plain: c[0], shift: c[1], altgr: c[2], altgr_shift: c[3] },
        }
    }
}

/// A keyboard layout.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Layout {
    Us,
    Uk,
    German,
    French,
    Spanish,
    Italian,
    Nordic,
    UsIntl,
}

// The tables, one cell per position of `POSITIONS` (48), separated by blanks. Dead keys are in the
// `dead` list of the layout. The tables are the PC layouts; a Mac has its own for the German, French and UK layouts (the `MAC_`
// tables, KEY-070), where Option is the AltGr key, and uses the PC table for the others.
const US: &str = r##"`~ 1! 2@ 3# 4$ 5% 6^ 7& 8* 9( 0) -_ =+  q w e r t y u i o p [{ ]}  a s d f g h j k l ;: '" \|  z x c v b n m ,< .> /?  ∅"##;
const UK: &str = r##"`¬¦ 1! 2" 3£ 4$€ 5% 6^ 7& 8* 9( 0) -_ =+  q w e r t y u i o p [{ ]}  a s d f g h j k l ;: '@ #~  z x c v b n m ,< .> /?  \|"##;
const DE: &str = r##"^° 1! 2" 3§ 4$ 5% 6& 7/{ 8([ 9)] 0=} ß?\ ´`  qQ@ w eE€ r t z u i o p ü +*~  a s d f g h j k l ö ä #'  y x c v b n mMµ ,; .: -_  <>|"##;
const FR: &str = r##"²∅ &1 é2~ "3# '4{ (5[ -6| è7` _8\ ç9^ à0@ )°] =+}  a z eE€ r t y u i o p ^¨ $£¤  q s d f g h j k l m ù%  *µ  w x c v b n ,? ;. :/ !§  <>"##;
const ES: &str = r##"ºª\ 1!| 2"@ 3·# 4$~ 5% 6&¬ 7/ 8( 9) 0= '? ¡¿  q w eE€ r t y u i o p `^[ +*]  a s d f g h j k l ñ ´¨{ ç§}  z x c v b n m ,; .: -_  <>"##;
const IT: &str = r##"\| 1! 2" 3£ 4$€ 5% 6& 7/ 8( 9) 0= '? ì^  q w eE€ r t y u i o p èé[ +*]  a s d f g h j k l òç@ à°# ù§  z x c v b n m ,; .: -_  <>"##;
const NORDIC: &str = r##"§½ 1! 2"@ 3#£ 4¤$ 5%€ 6& 7/{ 8([ 9)] 0=} +?\ ´`  q w eE€ r t y u i o p å ¨^~  a s d f g h j k l ö ä '*  z x c v b n m ,; .: -_  <>|"##;

// The Mac layouts (KEY-070): German, French and UK differ from the PC ones where the signs are (the data of the macOS layouts
// as xkeyboard-config has them, `symbols/macintosh_vndr`); the fourth character of a cell is Option+Shift.
const MAC_DE: &str = r##"^° 1! 2" 3§ 4$ 5%[ 6&] 7/|\ 8({ 9)} 0= ß? ´`  q w eE€ r t z u i o p ü +*  a s d f g h j k lL@ ö ä #'  y x c v b nN~ m ,; .: -_  <>"##;
const MAC_FR: &str = r##"@# &1 é2 "3 '4 (5{[ §6 è7 !8 ç9 à0 )°}] -_  a z e r t y u i o p ^¨ $*€  q s d f g h j k lL∅| m ù%  `£@#  w x c v b nN~ ,? ;. :/∅\ =+  <>"##;
const MAC_UK: &str = r##"§± 1! 2@€ 3£# 4$ 5% 6^ 7& 8* 9( 0) -_ =+  q w e r t y u i o p [{ ]}  a s d f g h j k l ;: '" \|  z x c v b n m ,< .> /?  `~"##;

impl Layout {
    pub const ALL: [Layout; 8] = [Layout::Us, Layout::Uk, Layout::German, Layout::French, Layout::Spanish, Layout::Italian, Layout::Nordic, Layout::UsIntl];

    /// The name in the settings file and in the names of the screenshots.
    pub fn id(self) -> &'static str {
        match self {
            Layout::Us => "us",
            Layout::Uk => "uk",
            Layout::German => "de",
            Layout::French => "fr",
            Layout::Spanish => "es",
            Layout::Italian => "it",
            Layout::Nordic => "nordic",
            Layout::UsIntl => "us-intl",
        }
    }

    pub fn from_id(id: &str) -> Option<Layout> {
        Layout::ALL.into_iter().find(|l| l.id() == id)
    }

    /// The name on the buttons.
    pub fn name(self) -> &'static str {
        match self {
            Layout::Us => "US QWERTY",
            Layout::Uk => "UK",
            Layout::German => "German QWERTZ",
            Layout::French => "French AZERTY",
            Layout::Spanish => "Spanish",
            Layout::Italian => "Italian",
            Layout::Nordic => "Nordic (SE, FI, NO, DK)",
            Layout::UsIntl => "US International",
        }
    }

    /// A longer name for a tooltip.
    pub fn about(self) -> &'static str {
        match self {
            Layout::German => "German (DE) and Swiss German (CH-de)",
            Layout::Nordic => "Swedish, Finnish, Norwegian and Danish: they differ in the letters ä ö å æ ø, which no shortcut uses",
            Layout::UsIntl => "US keyboard with dead keys for ' \" ` ~ ^",
            l => l.name(),
        }
    }

    /// The keyboard it usually comes on: the ISO one (tall Enter, the key left of Z) for all but the US layouts.
    pub fn iso(self) -> bool {
        !matches!(self, Layout::Us | Layout::UsIntl)
    }

    /// The characters that are dead keys on this layout: pressing them waits for the next key (the Mac has also `~` on Option+N).
    pub fn dead(self, mac: bool) -> &'static str {
        match self {
            Layout::German if mac => "^´`~",
            Layout::French if mac => "^¨`~",
            Layout::Us | Layout::Uk | Layout::Italian => "",
            Layout::German => "^´`",
            Layout::French => "^¨",
            Layout::Spanish => "`^´¨",
            Layout::Nordic => "´`¨^~",
            Layout::UsIntl => "`~'\"^",
        }
    }

    /// Does a Mac have a table of its own for this layout (KEY-070).
    pub fn has_mac_table(self) -> bool {
        matches!(self, Layout::German | Layout::French | Layout::Uk)
    }

    fn table(self, mac: bool) -> &'static str {
        if mac && self.has_mac_table() {
            return match self {
                Layout::German => MAC_DE,
                Layout::French => MAC_FR,
                _ => MAC_UK,
            };
        }
        match self {
            Layout::Us | Layout::UsIntl => US,
            Layout::Uk => UK,
            Layout::German => DE,
            Layout::French => FR,
            Layout::Spanish => ES,
            Layout::Italian => IT,
            Layout::Nordic => NORDIC,
        }
    }

    /// What each position types on a PC or on a Mac (`mac`), in the order of `POSITIONS` (parsed once).
    pub fn slots(self, mac: bool) -> &'static [Slot] {
        static CACHE: [OnceLock<Vec<Slot>>; 16] = [const { OnceLock::new() }; 16];
        let i = Layout::ALL.iter().position(|l| *l == self).unwrap_or(0) * 2 + usize::from(mac);
        CACHE[i].get_or_init(|| self.table(mac).split_whitespace().map(Slot::parse).collect())
    }

    /// The slot of a position.
    pub fn slot(self, mac: bool, pos: Key) -> Option<Slot> {
        let i = POSITIONS.iter().position(|p| *p == pos)?;
        self.slots(mac).get(i).copied()
    }

    /// Where the logical key is typed on this layout and how, preferring the plain key to Shift and AltGr.
    /// A key that types no character (Enter, F5, the arrows) sits where it is; `None`: this layout has no key
    /// for the character (a sign the layout does not have).
    pub fn place(self, mac: bool, key: Key) -> Option<Placed> {
        let Some(want) = char_of(key) else { return Some(Placed { pos: key, reach: Reach::Plain, dead: false }) };
        let slots = self.slots(mac);
        [Reach::Plain, Reach::Shift, Reach::AltGr, Reach::AltGrShift].into_iter().find_map(|reach| {
            POSITIONS.iter().zip(slots).find_map(|(pos, slot)| {
                let typed = match reach {
                    Reach::Plain => slot.plain,
                    Reach::Shift => slot.shift,
                    Reach::AltGr => slot.altgr,
                    Reach::AltGrShift => slot.altgr_shift,
                };
                // letters are matched by capital, signs as they are
                (typed.map(|c| c.to_ascii_uppercase()) == Some(want)).then(|| Placed { pos: *pos, reach, dead: self.dead(mac).contains(want) })
            })
        })
    }

    /// The legend of a position's key cap: what it types plain (a letter as a capital); where a digit needs Shift,
    /// that digit after it (`& 1`).
    pub fn legend(self, mac: bool, pos: Key) -> Option<String> {
        let s = self.slot(mac, pos)?;
        let plain = s.plain?;
        let upper: Vec<char> = plain.to_uppercase().collect();
        let first = match upper.as_slice() {
            [u] if plain.is_alphabetic() => u.to_string(),
            _ => plain.to_string(),
        };
        Some(match s.shift {
            Some(d) if d.is_ascii_digit() && !plain.is_ascii_digit() => format!("{first} {d}"),
            _ => first,
        })
    }

    /// The short name of a position for a panel: the character it types plain (the key left of Z has no US name).
    pub fn pos_name(self, mac: bool, pos: Key) -> String {
        self.legend(mac, pos).map(|l| l.split(' ').next().unwrap_or("").to_string()).filter(|l| !l.is_empty()).unwrap_or_else(|| super::model::key_text(pos))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap_view::layout;
    use crate::keymap_view::model::System;

    // spec: KEY-064
    #[test]
    fn key_064_every_table_has_a_cell_for_every_position_and_the_keys_the_picture_draws() {
        for l in Layout::ALL {
            assert_eq!(l.slots(false).len(), POSITIONS.len(), "{l:?} has a cell for each position");
            for iso in [false, true] {
                for system in System::ALL {
                    for pos in layout::keys_on(iso, system) {
                        // a key of the picture is either one that types a character and then the table has its cell, or it is none
                        if char_of(pos).is_some() || pos == ISO_EXTRA {
                            let slot = l.slot(false, pos).unwrap_or_else(|| panic!("{l:?} has no cell for {pos:?} (iso {iso})"));
                            assert!(slot.plain.is_some() || pos == Key::Backtick || pos == ISO_EXTRA, "{l:?}: {pos:?} types nothing plain");
                        }
                    }
                }
            }
            // an ISO layout has the key left of Z, and the US ones do not
            assert_eq!(l.slot(false, ISO_EXTRA).and_then(|s| s.plain).is_some(), l.iso(), "{l:?}");
        }
        // the letters: each letter of the alphabet is typed once on each layout, but for the ones that put one on AltGr
        for l in Layout::ALL {
            for c in 'A'..='Z' {
                let key = Key::from_name(&c.to_string()).unwrap();
                assert!(l.place(false, key).is_some_and(|p| p.reach == Reach::Plain), "{c} is typed plain on {l:?}");
            }
        }
    }

    // spec: KEY-064
    #[test]
    fn key_064_the_layouts_have_ids_and_names_and_the_default_keyboard_shape() {
        for l in Layout::ALL {
            assert_eq!(Layout::from_id(l.id()), Some(l));
            assert!(!l.name().is_empty() && !l.about().is_empty());
        }
        assert_eq!(Layout::from_id("dvorak"), None);
        assert!(!Layout::Us.iso() && Layout::German.iso() && Layout::Uk.iso());
        assert_eq!(Layout::ALL.len(), 8);
    }

    // spec: KEY-064
    #[test]
    fn key_064_a_logical_key_is_placed_where_the_layout_types_it() {
        let p = |l: Layout, k: Key| l.place(false, k).unwrap();
        // QWERTZ: Z is on the position of US Y, and Y on that of US Z
        assert_eq!(p(Layout::German, Key::Z).pos, Key::Y);
        assert_eq!(p(Layout::German, Key::Y).pos, Key::Z);
        assert_eq!(p(Layout::German, Key::OpenBracket), Placed { pos: Key::Num8, reach: Reach::AltGr, dead: false });
        assert_eq!(p(Layout::German, Key::Slash), Placed { pos: Key::Num7, reach: Reach::Shift, dead: false });
        assert_eq!(p(Layout::German, Key::Plus), Placed { pos: Key::CloseBracket, reach: Reach::Plain, dead: false });
        // AZERTY: A and Q, Z and W swap, the digits need Shift, M is right of L
        assert_eq!(p(Layout::French, Key::A).pos, Key::Q);
        assert_eq!(p(Layout::French, Key::Q).pos, Key::A);
        assert_eq!(p(Layout::French, Key::W).pos, Key::Z);
        assert_eq!(p(Layout::French, Key::Z).pos, Key::W);
        assert_eq!(p(Layout::French, Key::M).pos, Key::Semicolon);
        assert_eq!(p(Layout::French, Key::Num1), Placed { pos: Key::Num1, reach: Reach::Shift, dead: false });
        // US: the signs that need Shift, and nothing for what the layout does not type
        assert_eq!(p(Layout::Us, Key::Plus), Placed { pos: Key::Equals, reach: Reach::Shift, dead: false });
        assert_eq!(p(Layout::Us, Key::Backslash).reach, Reach::Plain);
        assert!(Layout::Us.place(false, Key::Num0).is_some());
        // a key that types no character is where it is
        assert_eq!(p(Layout::French, Key::Enter), Placed { pos: Key::Enter, reach: Reach::Plain, dead: false });
        // US International: the apostrophe is a dead key
        assert!(p(Layout::UsIntl, Key::Quote).dead && !p(Layout::Us, Key::Quote).dead);
        // the UK has the backslash on the key left of Z
        assert_eq!(p(Layout::Uk, Key::Backslash).pos, ISO_EXTRA);
        assert_eq!(Layout::Us.place(false, Key::Questionmark).map(|p| p.pos), Some(Key::Slash));
    }

    // spec: KEY-064
    #[test]
    fn key_064_the_legends_are_what_the_key_types() {
        assert_eq!(Layout::German.legend(false, Key::Y).as_deref(), Some("Z"));
        assert_eq!(Layout::French.legend(false, Key::Num1).as_deref(), Some("& 1"));
        assert_eq!(Layout::Us.legend(false, Key::Num1).as_deref(), Some("1"));
        assert_eq!(Layout::German.legend(false, Key::Minus).as_deref(), Some("ß"), "ß has no single capital: it stays");
        assert_eq!(Layout::Uk.legend(false, ISO_EXTRA).as_deref(), Some("\\"));
        assert_eq!(Layout::German.pos_name(false, Key::Y), "Z");
        assert_eq!(Layout::French.pos_name(false, Key::Num1), "&");
        assert_eq!(Layout::Us.pos_name(false, Key::Enter), "Enter");
    }

    // spec: KEY-070
    #[test]
    fn key_070_the_mac_tables_have_a_cell_for_every_position_and_exist_for_german_french_and_uk() {
        for l in Layout::ALL {
            assert_eq!(l.slots(true).len(), POSITIONS.len(), "{l:?} has a Mac cell for each position");
            // a layout with no Mac table of its own is the PC table
            assert_eq!(l.has_mac_table(), l.slots(true) != l.slots(false), "{l:?}");
            assert_eq!(l.slot(true, ISO_EXTRA).and_then(|s| s.plain).is_some(), l.iso(), "{l:?}");
            for c in 'A'..='Z' {
                let key = Key::from_name(&c.to_string()).unwrap();
                assert!(l.place(true, key).is_some_and(|p| p.reach == Reach::Plain), "{c} is typed plain on a {l:?} Mac");
            }
            // the digits are on the digit keys, plain or with Shift (AZERTY)
            for c in '0'..='9' {
                let key = Key::from_name(&c.to_string()).unwrap();
                assert!(l.place(true, key).is_some_and(|p| matches!(p.reach, Reach::Plain | Reach::Shift)), "{c} on a {l:?} Mac");
            }
        }
        assert_eq!(Layout::ALL.iter().filter(|l| l.has_mac_table()).count(), 3);
    }

    // spec: KEY-070
    #[test]
    fn key_070_a_german_mac_has_its_signs_on_option_and_option_shift() {
        let p = |k: Key| Layout::German.place(true, k).unwrap();
        // [ ] on Option+5 and 6, { } on 8 and 9, | on 7, and the backslash on Option+Shift+7 (the PC has them on 8 9 and ß)
        assert_eq!(p(Key::OpenBracket), Placed { pos: Key::Num5, reach: Reach::AltGr, dead: false });
        assert_eq!(p(Key::CloseBracket), Placed { pos: Key::Num6, reach: Reach::AltGr, dead: false });
        assert_eq!(p(Key::OpenCurlyBracket), Placed { pos: Key::Num8, reach: Reach::AltGr, dead: false });
        assert_eq!(p(Key::CloseCurlyBracket), Placed { pos: Key::Num9, reach: Reach::AltGr, dead: false });
        assert_eq!(p(Key::Pipe), Placed { pos: Key::Num7, reach: Reach::AltGr, dead: false });
        assert_eq!(p(Key::Backslash), Placed { pos: Key::Num7, reach: Reach::AltGrShift, dead: false });
        assert!(Reach::AltGrShift.adds_shift() && Reach::Shift.adds_shift() && !Reach::AltGr.adds_shift() && !Reach::Plain.adds_shift());
        // the PC table is the same as before
        assert_eq!(Layout::German.place(false, Key::OpenBracket).map(|p| p.pos), Some(Key::Num8));
        assert_eq!(Layout::German.place(false, Key::Backslash).map(|p| (p.pos, p.reach)), Some((Key::Minus, Reach::AltGr)));
        // the Mac's own legends: the key right of the 0 is ß, the key left of 1 is the circumflex, and the @ is on Option+L
        assert_eq!(Layout::German.legend(true, Key::Minus).as_deref(), Some("ß"));
        assert_eq!(Layout::German.slot(true, Key::L).and_then(|s| s.altgr), Some('@'));
        assert_eq!(Layout::German.slot(true, Key::Q).and_then(|s| s.altgr), None, "the @ is not on Option+Q as on a PC");
        // the tilde is a dead key on Option+N
        assert!(Layout::German.dead(true).contains('~') && !Layout::German.dead(false).contains('~'));
    }

    // spec: KEY-070
    #[test]
    fn key_070_a_french_mac_has_azerty_with_its_signs_on_option_and_option_shift_and_a_uk_mac_the_section_key() {
        let p = |k: Key| Layout::French.place(true, k).unwrap();
        // { } on Option+( and ), [ ] on Option+Shift+( and ), | on Option+Shift+L, the backslash on Option+Shift+:
        assert_eq!(p(Key::OpenCurlyBracket), Placed { pos: Key::Num5, reach: Reach::AltGr, dead: false });
        assert_eq!(p(Key::OpenBracket), Placed { pos: Key::Num5, reach: Reach::AltGrShift, dead: false });
        assert_eq!(p(Key::CloseBracket), Placed { pos: Key::Minus, reach: Reach::AltGrShift, dead: false });
        assert_eq!(p(Key::Pipe), Placed { pos: Key::L, reach: Reach::AltGrShift, dead: false });
        assert_eq!(p(Key::Backslash), Placed { pos: Key::Period, reach: Reach::AltGrShift, dead: false });
        // AZERTY: A and Q, Z and W swap, M is right of L, the comma is on the key of M and the equals sign on that of the slash
        assert_eq!((p(Key::A).pos, p(Key::Q).pos, p(Key::W).pos, p(Key::Z).pos, p(Key::M).pos), (Key::Q, Key::A, Key::Z, Key::W, Key::Semicolon));
        assert_eq!((p(Key::Comma).pos, p(Key::Equals).pos), (Key::M, Key::Slash));
        // the dead keys: the circumflex and the grave, the tilde on Option+N
        assert!(Layout::French.dead(true).contains('~') && Layout::French.dead(true).contains('`'));
        // the UK Mac: the section sign on the key left of 1, the backtick on the key left of Z, the backslash on the key left of Enter
        assert_eq!(Layout::Uk.legend(true, Key::Backtick).as_deref(), Some("§"));
        assert_eq!(Layout::Uk.place(true, Key::Backtick), Some(Placed { pos: ISO_EXTRA, reach: Reach::Plain, dead: false }));
        assert_eq!(Layout::Uk.place(true, Key::Backslash).map(|p| p.pos), Some(Key::Backslash));
        assert_eq!(Layout::Uk.place(false, Key::Backslash).map(|p| p.pos), Some(ISO_EXTRA), "the PC has it left of Z");
        assert_eq!(Layout::Uk.slot(true, Key::Num2).map(|s| (s.plain, s.shift, s.altgr)), Some((Some('2'), Some('@'), Some('€'))));
    }
}
