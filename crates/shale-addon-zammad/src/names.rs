//! A name that works on every system (VAULT-026): the add-on needs it for the name of a state file and for the name hint of a
//! new note. It is the rule of the core's `fsutil::portable_name`, copied because an add-on depends on no Shale code
//! (BUILD-056); the state files of an install made before the move keep their names only when the two stay equal.

/// `name` with no character that Windows forbids, no trailing dot or space, no device name, at most `max_bytes` long.
pub fn portable_name(name: &str, max_bytes: usize) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { '-' } else { c }).collect();
    let clean = clean.trim_end_matches(['.', ' ']);
    let mut budget = max_bytes;
    loop {
        let cut = cut_keeping_extension(clean, budget);
        let fixed = avoid_device_name(&cut);
        if fixed.len() <= max_bytes || budget == 0 {
            return fixed;
        }
        budget -= 1;
    }
}

/// `name` cut to `max` bytes at a character boundary, the extension (from the last dot) kept when it is shorter than `max`.
fn cut_keeping_extension(name: &str, max: usize) -> String {
    if name.len() <= max {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i < max => name.split_at(i),
        _ => (name, ""),
    };
    let mut end = max - ext.len();
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", stem[..end].trim_end_matches(['.', ' ']))
}

/// `NUL` → `NUL_`, `con.txt` → `con_.txt`: Windows treats the part before the first dot as a device.
fn avoid_device_name(name: &str) -> String {
    let base = name.split('.').next().unwrap_or("");
    let upper = base.trim_end().to_ascii_uppercase();
    let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (upper.len() == 4 && (upper.starts_with("COM") || upper.starts_with("LPT")) && matches!(upper.as_bytes()[3], b'1'..=b'9'));
    if device {
        format!("{base}_{}", &name[base.len()..])
    } else {
        name.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: ZAM-050
    #[test]
    fn portable_names_have_no_forbidden_characters_no_trailing_dots_and_no_device_names() {
        assert_eq!(portable_name("a<b>c:d\"e/f\\g|h?i*j", 127), "a-b-c-d-e-f-g-h-i-j");
        assert_eq!(portable_name("tab\there\nnew", 127), "tab-here-new");
        assert_eq!(portable_name("Bericht 2026 – Übersicht.docx", 127), "Bericht 2026 – Übersicht.docx", "everything else stays");
        assert_eq!(portable_name("name. . ", 127), "name");
        assert_eq!(portable_name("...", 127), "");
        assert_eq!(portable_name("NUL", 127), "NUL_");
        assert_eq!(portable_name("con.txt", 127), "con_.txt");
        assert_eq!(portable_name("COM1", 127), "COM1_");
        assert_eq!(portable_name("COM10", 127), "COM10");
    }

    // spec: ZAM-050
    #[test]
    fn a_long_name_is_cut_at_a_character_boundary_and_keeps_a_short_extension() {
        let long = "ä".repeat(100);
        let cut = portable_name(&long, 31);
        assert!(cut.len() <= 31 && cut.chars().all(|c| c == 'ä'), "{cut}");
        assert_eq!(portable_name(&format!("{}.pdf", "x".repeat(50)), 20), format!("{}.pdf", "x".repeat(16)));
        assert_eq!(portable_name("short", 20), "short");
    }
}
