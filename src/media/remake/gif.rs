//! GIF: the size and whether it has more than one picture. A GIF is only ever decoded and written anew.

use super::Meta;

/// Steps over a chain of data blocks, each led by its length; the position after the empty one.
fn after_blocks(bytes: &[u8], mut pos: usize) -> Option<usize> {
    loop {
        let len = usize::from(*bytes.get(pos)?);
        pos += 1 + len;
        if len == 0 {
            return Some(pos);
        }
    }
}

/// The bytes of a colour table that the flags of a screen or picture descriptor announce.
fn table(flags: u8) -> usize {
    if flags & 0x80 == 0 {
        0
    } else {
        3 << ((flags & 7) + 1)
    }
}

pub(super) fn inspect(bytes: &[u8]) -> Option<Meta> {
    let side = |at: usize| -> Option<u32> { Some(u32::from(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))) };
    let mut meta = Meta { width: side(6)?, height: side(8)?, ..Meta::default() };
    let mut pos = 13 + table(*bytes.get(10)?);
    let mut pictures = 0;
    loop {
        match *bytes.get(pos)? {
            0x3B => break,
            0x21 => pos = after_blocks(bytes, pos + 2)?,
            0x2C => {
                pictures += 1;
                if pictures > 1 {
                    meta.animated = true;
                    break;
                }
                // the descriptor, its colour table and the code size come before the data
                pos = after_blocks(bytes, pos + 11 + table(*bytes.get(pos + 9)?))?;
            }
            _ => return None,
        }
    }
    (pictures > 0).then_some(meta)
}
