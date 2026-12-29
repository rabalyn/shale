//! Names and e-mail addresses as they are written: a list of addresses read into names and addresses, a name put in the order
//! "first last", the addresses found in a text. Pure: text in, text out.

use shale_people::name_from_email;

/// "Müller, Hans" → "Hans Müller"; quotes and extra spaces removed.
pub fn clean_name(n: &str) -> String {
    let n = n.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    let n = match n.split_once(',') {
        Some((last, first)) if !first.trim().is_empty() && !last.trim().is_empty() && !first.contains(',') && last.split_whitespace().count() <= 2 => format!("{} {}", first.trim(), last.trim()),
        _ => n.to_string(),
    };
    n.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `"Müller, Hans" <h@x.de>, info@y.de, Team <t@z>` → [(name, email)].
/// An unquoted name can also contain a comma before its given name and address (PPL-058).
pub fn parse_addresses(list: &str) -> Vec<(String, String)> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut angle) = (false, false);
    for (i, c) in list.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '<' => angle = true,
            '>' => angle = false,
            ',' | ';' if !quoted && !angle => {
                let in_name = c == ','
                    && !cur.trim().is_empty()
                    && !cur.contains(['@', '<', '"'])
                    && list[i + 1..].split([',', ';']).next().and_then(|next| next.split_once('<')).is_some_and(|(name, _)| !name.trim().is_empty() && !name.contains(['@', '"']));
                if !in_name {
                    parts.push(std::mem::take(&mut cur));
                    continue;
                }
            }
            _ => {}
        }
        cur.push(c);
    }
    parts.push(cur);
    parts
        .into_iter()
        .filter_map(|p| {
            let p = p.trim();
            if p.is_empty() {
                return None;
            }
            let (name, email) = match (p.rfind('<'), p.rfind('>')) {
                (Some(a), Some(b)) if b > a => (p[..a].trim().to_string(), p[a + 1..b].trim().to_string()),
                _ if p.contains('@') && !p.contains(' ') => (String::new(), p.to_string()),
                _ => (p.to_string(), String::new()),
            };
            let email = email.trim_start_matches("mailto:").to_lowercase();
            let mut name = clean_name(&crate::remote_text::plain_name(&name));
            if name.is_empty() || name.contains('@') {
                name = name_from_email(&email);
            }
            (!name.is_empty() || !email.is_empty()).then_some((name, email))
        })
        .collect()
}

/// Words with an @ in a text, as e-mail addresses.
pub fn emails_in(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '[' | ']' | ',' | ';' | '"' | '\'' | '|'))
        .map(|w| w.trim_matches(|c: char| c == '.' || c == ':' || c == '*').trim_start_matches("mailto:"))
        .filter(|w| {
            let mut it = w.splitn(2, '@');
            let (a, b) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
            !a.is_empty() && b.contains('.') && !b.starts_with('.') && !b.contains('@')
        })
        .map(|w| w.to_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ppl_058_a_comma_in_an_unquoted_display_name_does_not_separate_two_entries() {
        let person = |name: &str, email: &str| (name.to_owned(), email.to_owned());
        assert_eq!(parse_addresses("Müller, Hans <h@x.org>"), vec![person("Hans Müller", "h@x.org")]);
        assert_eq!(parse_addresses("a@x.org, b@y.org"), vec![person("A", "a@x.org"), person("B", "b@y.org")]);
        assert_eq!(parse_addresses("a@x.org,b@y.org ,"), vec![person("A", "a@x.org"), person("B", "b@y.org")]);
        assert_eq!(parse_addresses("a@x.org; b@y.org"), vec![person("A", "a@x.org"), person("B", "b@y.org")]);
        assert_eq!(parse_addresses("a@x.org, Mustermann, Max <m@x.org>, \"Roe, Jane\" <j@x.org>"), vec![person("A", "a@x.org"), person("Max Mustermann", "m@x.org"), person("Jane Roe", "j@x.org")]);
        assert_eq!(parse_addresses("Mustermann, Max <m@x.org>, a@x.org"), vec![person("Max Mustermann", "m@x.org"), person("A", "a@x.org")]);
        assert_eq!(parse_addresses("Ada; Bob <b@y.org>"), vec![person("Ada", ""), person("Bob", "b@y.org")]);
        assert_eq!(parse_addresses("Ada, \"Bob Roe\" <b@y.org>"), vec![person("Ada", ""), person("Bob Roe", "b@y.org")]);
        assert_eq!(parse_addresses("Ada, <b@y.org>"), vec![person("Ada", ""), person("B", "b@y.org")]);
        assert_eq!(parse_addresses("Ada, Bob"), vec![person("Ada", ""), person("Bob", "")]);
        assert!(parse_addresses("").is_empty());
        assert!(parse_addresses(" , ; ").is_empty());
    }
}
