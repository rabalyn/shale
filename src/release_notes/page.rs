//! The text the release notes tab shows (UPD-036): the notes of some versions as one markdown
//! note for the reading view, with the issue numbers of the changelog (`#123`) made links to the
//! project's public issue page. The overview is drawn by the tab itself ([`super::ui`]).

use super::changelog::{Section, UNRELEASED};
use super::plan::{Line, Mark};

/// Where the issue `#N` of the changelog is on the web.
pub const ISSUES: &str = "https://github.com/rabalyn/shale/issues/";

/// `2026-11-27` (local time) of a unix time.
pub fn day(unix: i64) -> String {
    let (days, _) = crate::time::utc_to_local(unix);
    let (y, m, d) = crate::time::civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The notes of `versions` (names of sections, in the order to show them), as markdown. A name the changelog does not have is left out.
pub fn markdown(sections: &[Section], versions: &[String], lines: &[Line]) -> String {
    let mut out = String::new();
    for name in versions {
        let Some(section) = sections.iter().find(|s| &s.version == name) else { continue };
        let unreleased = section.version == UNRELEASED;
        if unreleased {
            out.push_str("## Not released yet\n\nThese changes are after the last release and are in this program.\n\n");
        } else {
            out.push_str(&format!("## Shale {}\n\n", section.version));
            let mut facts = Vec::new();
            if let Some(date) = &section.date {
                facts.push(format!("Released {date}."));
            }
            match lines.iter().find(|l| &l.version == name).map(|l| &l.mark) {
                Some(Mark::Running { since }) => facts.push(format!("You are using this version; it first ran here on {}.", day(*since))),
                Some(Mark::Installed { since }) => facts.push(format!("It ran here on {}.", day(*since))),
                Some(Mark::Skipped) => facts.push("You skipped this version: it never ran here.".to_string()),
                _ => {}
            }
            if !facts.is_empty() {
                out.push_str(&format!("*{}*\n\n", facts.join(" ")));
            }
        }
        if section.body.trim().is_empty() {
            out.push_str("No notes.\n\n");
        } else {
            out.push_str(&link_issues(&section.body));
            out.push_str("\n\n");
        }
    }
    out.trim_end().to_string() + "\n"
}

/// `text` with every `#123` written as a link to the issue of that number. Not touched: code (a fenced block, text between
/// backticks), a number that is part of a word, a link or an address (`a#1`, `[#1](…)`, `…/issues#1`).
pub fn link_issues(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 8);
    let mut fenced = false;
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fenced = !fenced;
            out.push_str(line);
        } else if fenced {
            out.push_str(line);
        } else {
            link_line(line, &mut out);
        }
    }
    out
}

fn link_line(line: &str, out: &mut String) {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut code = false;
    let mut prev: Option<char> = None;
    while i < bytes.len() {
        let c = line[i..].chars().next().expect("a char at a boundary");
        if c == '`' {
            code = !code;
        }
        if c == '#' && !code {
            let digits = bytes[i + 1..].iter().take_while(|b| b.is_ascii_digit()).count();
            let before_ok = !out.ends_with("](") && prev.is_none_or(|p| !(p.is_alphanumeric() || matches!(p, '[' | '/' | '#' | '&' | '_' | '-' | '=' | '?')));
            let after_ok = line[i + 1 + digits..].chars().next().is_none_or(|n| !(n.is_alphanumeric() || n == '_'));
            if (1..=7).contains(&digits) && before_ok && after_ok {
                let number = &line[i + 1..i + 1 + digits];
                out.push_str(&format!("[#{number}]({ISSUES}{number})"));
                i += 1 + digits;
                prev = number.chars().last();
                continue;
            }
        }
        out.push(c);
        prev = Some(c);
        i += c.len_utf8();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: UPD-036
    #[test]
    fn upd_036_issue_numbers_become_links_and_code_words_and_addresses_stay() {
        let a = "Fixed (#12) and #7, #8.";
        assert_eq!(link_issues(a), format!("Fixed ([#12]({ISSUES}12)) and [#7]({ISSUES}7), [#8]({ISSUES}8)."));
        for same in ["`#12` in code", "word#12", "[#12](https://example.org)", "https://example.org/a#12", "# heading", "#abc", "#12x", "#12345678", "color #fff", "&#123;", "[a](#12)"] {
            assert_eq!(link_issues(same), same, "{same}");
        }
        assert_eq!(link_issues("```\n#12\n```\n#13"), format!("```\n#12\n```\n[#13]({ISSUES}13)"));
        assert_eq!(link_issues("ünï #5"), format!("ünï [#5]({ISSUES}5)"), "multi-byte text is kept whole");
    }

    fn section(v: &str, body: &str) -> Section {
        Section { version: v.into(), date: (v != UNRELEASED).then(|| "2026-11-26".into()), body: body.into() }
    }

    // spec: UPD-036
    #[test]
    fn upd_036_the_notes_of_several_versions_are_one_note_with_a_heading_each() {
        let s = [section(UNRELEASED, "- new"), section("0.8.2", "### Fixed\n\n- a (#3)"), section("0.8.1", "")];
        let lines = [
            Line { version: "0.8.2".into(), date: None, mark: Mark::Installed { since: 86_400 * 20_000 } },
            Line { version: "0.8.1".into(), date: None, mark: Mark::Skipped },
        ];
        let md = markdown(&s, &["0.8.2".into(), "0.8.1".into(), UNRELEASED.into(), "9.9.9".into()], &lines);
        let at = |t: &str| md.find(t).unwrap_or_else(|| panic!("{t} in {md}"));
        assert!(at("## Shale 0.8.2") < at("## Shale 0.8.1") && at("## Shale 0.8.1") < at("## Not released yet"), "{md}");
        assert!(md.contains("Released 2026-11-26. It ran here on "), "{md}");
        assert!(md.contains("You skipped this version: it never ran here."), "{md}");
        assert!(md.contains("No notes."), "{md}");
        assert!(md.contains(&format!("[#3]({ISSUES}3)")), "{md}");
        assert!(!md.contains("9.9.9"), "a version the changelog does not have is left out");
    }
}
