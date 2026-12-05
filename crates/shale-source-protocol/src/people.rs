//! What an add-on and the host both need to know about people (EXT-114, ZAM-062, PPL-001): whether an address is no person. The one
//! place for it, so the host's import of contacts and a source of contacts agree.

/// Addresses that are no person (newsletters, systems).
pub fn is_robot(email: &str) -> bool {
    let local = email.split('@').next().unwrap_or("");
    ["noreply", "no-reply", "donotreply", "do-not-reply", "mailer-daemon", "postmaster", "notification", "notifications", "bounce"].iter().any(|r| local.contains(r))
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
}
