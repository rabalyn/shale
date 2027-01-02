//! The two ids a drawing's labels hold (SHAPE-065, SHAPE-083): the id of a device's details and the address of an inventory's object. What
//! is read is hostile: each is taken only in its one plain form.

/// Most characters of a value of one line.
pub const MAX_TEXT: usize = 1_000;

/// The id of a device's details: 128 random bits, the file name and the value in a drawing's label.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct DetailsId([u8; 16]);

impl DetailsId {
    /// The caller gets the bytes from the system's random numbers. Only the panel makes ids, so tests only until then.
    #[cfg(test)]
    pub fn new(random: [u8; 16]) -> Self {
        DetailsId(random)
    }

    /// Exactly 32 lower-case hex digits.
    pub fn parse(s: &str) -> Option<Self> {
        if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return None;
        }
        u128::from_str_radix(s, 16).ok().map(|n| DetailsId(n.to_be_bytes()))
    }

    pub fn as_hex(&self) -> String {
        format!("{:032x}", u128::from_be_bytes(self.0))
    }
}

/// The address of an object of an inventory. It is never fetched by this module.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ObjectUrl(String);

impl ObjectUrl {
    /// `http` or `https` with a host, without a user, at most 1,000 characters, no space or hidden character.
    pub fn parse(s: &str) -> Option<Self> {
        let rest = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://"))?;
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let plain = s.chars().count() <= MAX_TEXT && !s.chars().any(|c| c.is_whitespace() || c.is_control() || is_hidden_char(c));
        (plain && !host.is_empty() && !host.starts_with(':') && !host.contains(['@', '\\'])).then(|| ObjectUrl(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Characters that change the direction of text or hide themselves.
pub(super) fn is_hidden_char(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}
