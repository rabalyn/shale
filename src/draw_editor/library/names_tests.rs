use super::names::*;
use crate::shapes::board_file::Refused;
use crate::shapes::ROLES;

// spec: SHAPE-019, SHAPE-007
#[test]
fn shape_019_every_role_and_kind_has_words_and_an_unknown_kind_shows_its_id() {
    for role in ROLES {
        let name = role_name(role);
        assert!(name.starts_with(char::is_uppercase) && !name.contains('-'), "{role}: {name}");
    }
    assert_eq!(shown_kind("ethernet"), "LAN");
    assert_eq!(shown_kind("fibre-mm"), "Fibre MM");
    assert_eq!(kind_choice("other"), "Other");
    assert_eq!(kind_choice("new-plug"), "new-plug");
}

// spec: SHAPE-099
#[test]
fn shape_099_every_reason_of_a_refused_step_has_its_own_sentence() {
    let all = [Refused::ReadOnly, Refused::Unreadable, Refused::Full, Refused::Gone, Refused::Changed];
    let said: std::collections::HashSet<String> = all.iter().map(|why| refusal(*why)).collect();
    assert_eq!(said.len(), all.len());
    assert!(said.iter().all(|s| s.contains(' ') && !s.starts_with("shapes-")), "{said:?}");
}
