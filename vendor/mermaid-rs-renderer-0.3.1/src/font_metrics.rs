//! The few things `text_metrics` reads from a font, on skrifa (Shale, #268).
//!
//! Upstream reads them with `ttf-parser` (RUSTSEC-2026-0192, unmaintained). This module follows
//! `ttf_parser::Face` 0.25 rule by rule, so that the measured widths, which decide the layout of
//! every diagram, stay the same to the last bit:
//!
//! * a font is refused when `head` (at least 54 bytes, units per em 16..=16384, `indexToLocFormat`
//!   0 or 1), `hhea` (at least 36 bytes) or `maxp` (version 0.5 or 1.0, at least one glyph) is
//!   missing or malformed, or when the face index does not exist (a single font only has index 0);
//! * a character is looked up in every Unicode `cmap` subtable in file order (platform 0, platform 3
//!   encoding 1, platform 3 encoding 10 with format 12 or 13) and the first hit wins; format 0 does
//!   not map to glyph 0;
//! * an advance is the `hmtx` record of the glyph, the last record for the glyphs after the long
//!   records, and none for a glyph the table does not cover (or no table, or one that is too short).
//!
//! Nothing here panics on a broken font: every read is checked.

use skrifa::raw::{
    FontRef, TableProvider,
    tables::cmap::{CmapSubtable, PlatformId},
    types::Tag,
};

/// The `hmtx` table with the number of its long records and of the glyphs it covers.
struct Hmtx<'a> {
    data: &'a [u8],
    long_records: u16,
    glyphs: u16,
}

/// A parsed face: what `ttf_parser::Face` gave `text_metrics`.
pub(crate) struct Face<'a> {
    font: FontRef<'a>,
    units_per_em: u16,
    hmtx: Option<Hmtx<'a>>,
}

fn be_u16(data: &[u8], at: usize) -> Option<u16> {
    let bytes: [u8; 2] = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

fn be_u32(data: &[u8], at: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
    Some(u32::from_be_bytes(bytes))
}

impl<'a> Face<'a> {
    /// `ttf_parser::Face::parse(data, index)`, as an `Option`.
    pub(crate) fn parse(data: &'a [u8], index: u32) -> Option<Self> {
        let font = FontRef::from_index(data, index).ok()?;
        let table = |tag: &[u8; 4]| font.table_data(Tag::new(tag)).map(|data| data.as_bytes());

        let head = table(b"head")?;
        if head.len() < 54 {
            return None;
        }
        let units_per_em = be_u16(head, 18)?;
        let index_to_loc_format = be_u16(head, 50)?;
        if !(16..=16384).contains(&units_per_em) || index_to_loc_format > 1 {
            return None;
        }

        let hhea = table(b"hhea")?;
        if hhea.len() < 36 {
            return None;
        }
        let long_records = be_u16(hhea, 34)?;

        let maxp = table(b"maxp")?;
        if !matches!(be_u32(maxp, 0)?, 0x0000_5000 | 0x0001_0000) {
            return None;
        }
        let glyphs = be_u16(maxp, 4)?;
        if glyphs == 0 {
            return None;
        }

        let hmtx = table(b"hmtx").and_then(|data| {
            if long_records == 0 || data.len() < usize::from(long_records) * 4 {
                return None;
            }
            Some(Hmtx {
                data,
                long_records,
                glyphs: glyphs.max(long_records),
            })
        });

        Some(Self {
            font,
            units_per_em,
            hmtx,
        })
    }

    pub(crate) fn units_per_em(&self) -> u16 {
        self.units_per_em
    }

    /// The glyph of a character in the first Unicode `cmap` subtable that has one.
    pub(crate) fn glyph_index(&self, ch: char) -> Option<u16> {
        let cmap = self.font.cmap().ok()?;
        for record in cmap.encoding_records() {
            let Ok(subtable) = record.subtable(cmap.offset_data()) else {
                continue;
            };
            let unicode = match record.platform_id() {
                PlatformId::Unicode => true,
                PlatformId::Windows => match record.encoding_id() {
                    1 => true,
                    10 => matches!(
                        subtable,
                        CmapSubtable::Format12(_) | CmapSubtable::Format13(_)
                    ),
                    _ => false,
                },
                _ => false,
            };
            if !unicode {
                continue;
            }
            let Some(glyph) = subtable.map_codepoint(u32::from(ch)) else {
                continue;
            };
            let glyph = glyph.to_u32();
            if glyph == 0 && matches!(subtable, CmapSubtable::Format0(_)) {
                continue;
            }
            if let Ok(glyph) = u16::try_from(glyph) {
                return Some(glyph);
            }
        }
        None
    }

    /// The horizontal advance of a glyph in font units.
    pub(crate) fn glyph_hor_advance(&self, glyph: u16) -> Option<u16> {
        let hmtx = self.hmtx.as_ref()?;
        if glyph >= hmtx.glyphs {
            return None;
        }
        let record = glyph.min(hmtx.long_records - 1);
        be_u16(hmtx.data, usize::from(record) * 4)
    }
}
