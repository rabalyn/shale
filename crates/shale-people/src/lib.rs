//! What an add-on and the host both need to know about people (EXT-114, ZAM-062, PPL-001): whether an address is no person, the name an
//! address stands for, and which contacts a typed text suggests (mail completion and the attendees of an event, CAL-048). The one
//! place for it, so the host's import of contacts, a source of contacts, and every place that completes people agree.

/// Addresses that are no person (newsletters, systems).
pub fn is_robot(email: &str) -> bool {
    let local = email.split('@').next().unwrap_or("");
    ["noreply", "no-reply", "donotreply", "do-not-reply", "mailer-daemon", "postmaster", "notification", "notifications", "bounce"].iter().any(|r| local.contains(r))
}

/// A name from an address when none was given: "hans.mueller@x.de" becomes "Hans Mueller" (the local part, split at `.`, `_`, `-` and `+`,
/// parts of digits left out, each part capitalised). Empty when the local part has nothing of letters.
pub fn name_from_email(email: &str) -> String {
    let local = email.split('@').next().unwrap_or("");
    local
        .split(['.', '_', '-', '+'])
        .filter(|p| !p.is_empty() && !p.chars().all(|c| c.is_ascii_digit()))
        .map(|p| {
            let mut c = p.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Is `typed` long enough for [`suggest`] to offer anybody?
pub fn enough_to_suggest(typed: &str) -> bool {
    typed.trim().to_lowercase().chars().count() >= 2
}

/// The best candidates `(name, address)` for what is typed (CAL-048, MAIL-128): those whose name and address together contain every word of
/// `typed`, those whose name or address starts with the whole text first, then the order of `contacts`; `typed` shorter than two characters
/// ([`enough_to_suggest`]) suggests nothing; a candidate for which `skip` is true is left out; at most `limit`.
pub fn suggest(contacts: &[(String, String)], typed: &str, limit: usize, skip: impl Fn(&(String, String)) -> bool) -> Vec<(String, String)> {
    if !enough_to_suggest(typed) {
        return vec![];
    }
    let q = typed.trim().to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut scored: Vec<(u8, usize, &(String, String))> = contacts
        .iter()
        .enumerate()
        .filter(|(_, c)| !skip(c))
        .filter_map(|(i, c)| {
            let hay = format!("{} {}", c.0.to_lowercase(), c.1.to_lowercase());
            if !words.iter().all(|w| hay.contains(w)) {
                return None;
            }
            let starts = c.0.to_lowercase().starts_with(&q) || c.1.to_lowercase().starts_with(&q);
            Some((if starts { 0 } else { 1 }, i, c))
        })
        .collect();
    scored.sort_by_key(|(s, i, _)| (*s, *i));
    scored.into_iter().take(limit).map(|(_, _, c)| c.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-114
    #[test]
    fn ext_114_a_system_address_is_a_robot_and_a_person_is_not() {
        for robot in ["noreply@example.org", "no-reply@example.org", "mailer-daemon@x.org", "bounce+123@x.org", "notifications@hub.example"] {
            assert!(is_robot(robot), "{robot}");
        }
        for person in ["ann@example.org", "julia.agent@example.org", "", "reply@example.org"] {
            assert!(!is_robot(person), "{person}");
        }
    }

    // spec: ZAM-061, ZAM-062
    #[test]
    fn zam_062_is_robot_is_the_one_of_the_import() {
        // the words of the import's check, which the contacts of Zammad use for the address and the login of a user: the part before the `@` holds one
        for word in ["noreply", "no-reply", "donotreply", "do-not-reply", "mailer-daemon", "postmaster", "notification", "notifications", "bounce"] {
            assert!(is_robot(&format!("{word}@example.org")) && is_robot(&format!("x-{word}-y@example.org")), "{word}");
            assert!(!is_robot(&format!("ann@{word}.example.org")), "only the part before the @ counts: {word}");
        }
        // a login that is no address is checked as it is, as Zammad logins are
        assert!(is_robot("noreply") && !is_robot("julia"));
    }

    // spec: CAL-048, CAL-050
    #[test]
    fn cal_048_a_name_is_made_from_the_local_part_of_an_address() {
        assert_eq!(name_from_email("hans.mueller@x.de"), "Hans Mueller");
        assert_eq!(name_from_email("jane_roe+tag@x.de"), "Jane Roe Tag");
        assert_eq!(name_from_email("1234@x.de"), "");
    }

    // spec: CAL-048, MAIL-128
    #[test]
    fn cal_048_the_suggestions_hold_every_word_and_put_a_start_first() {
        let c = |n: &str, a: &str| (n.to_string(), a.to_string());
        let all = [c("Anna Roe", "anna@x.org"), c("Jane Roe", "jane@x.org"), c("Roe Jim", "jim@y.org"), c("Bob", "")];
        let names = |typed: &str| suggest(&all, typed, 10, |_| false).into_iter().map(|c| c.0).collect::<Vec<_>>();
        assert_eq!(names("roe"), ["Roe Jim", "Anna Roe", "Jane Roe"], "a start first, then the order of the list");
        assert_eq!(names("jane x.org"), ["Jane Roe"], "every word, in the name or the address");
        assert_eq!(names("b"), Vec::<String>::new(), "one character suggests nothing");
        assert_eq!(names("bob"), ["Bob"], "a person without an address is suggested too");
        assert_eq!(suggest(&all, "roe", 1, |_| false).len(), 1);
        assert_eq!(suggest(&all, "roe", 10, |c| c.1.starts_with("jane")).len(), 2);
    }
}
