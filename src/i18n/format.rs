//! Numbers as the language writes them (LANG-011). Fluent's own `NUMBER()` is not locale-aware in `fluent-bundle` 0.16
//! (ADR-0071 §5), so the separator between groups of three digits is a message of the language file (`number-group`).
//! Month and weekday names and date patterns follow in their own change (#1216, LANG-011 stays SHOULD BE until then).

use super::I18n;

/// A separator is at most this many characters, whatever a language file says.
const MAX_SEPARATOR_CHARS: usize = 4;

impl I18n {
    /// `n` with the language's separator between groups of three digits (`12,345` in English, `12.345` in German).
    pub(super) fn int(&self, n: usize) -> String {
        let sep: String = self.tr("number-group").chars().take(MAX_SEPARATOR_CHARS).collect();
        let digits = n.to_string();
        let mut out = String::with_capacity(digits.len() + digits.len() / 3 * sep.len());
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push_str(&sep);
            }
            out.push(c);
        }
        out
    }
}
