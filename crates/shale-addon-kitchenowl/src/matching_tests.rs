use super::*;

fn items(names: &[&str]) -> Vec<Item> {
    names.iter().enumerate().map(|(n, name)| Item { id: n as u64 + 1, name: (*name).to_string() }).collect()
}

// spec: KOW-006
#[test]
fn kow_006_names_match_without_case_accents_and_ligatures() {
    for (typed, name, same) in [
        ("milk", "Milk", true),
        ("  MILK ", "milk", true),
        ("kasebrotchen", "K\u{e4}sebr\u{f6}tchen", true),
        ("K\u{c4}SEBR\u{d6}TCHEN", "K\u{e4}sebr\u{f6}tchen", true),
        ("Ka\u{308}sebro\u{308}tchen", "K\u{e4}sebr\u{f6}tchen", true),
        ("creme fraiche", "Cr\u{e8}me fra\u{ee}che", true),
        ("oeufs", "\u{153}ufs", true),
        ("strasse", "Stra\u{df}e", true),
        ("smorrebrod", "Sm\u{f8}rrebr\u{f8}d", true),
        ("zurek", "\u{17c}urek", true),
        ("oe", "\u{f6}", false),
        ("Kaesebroetchen", "K\u{e4}sebr\u{f6}tchen", false),
        ("oat  milk", "oat milk", false),
        ("milks", "milk", false),
        // other scripts: case only
        ("\u{43c}\u{43e}\u{439}", "\u{43c}\u{43e}\u{438}", false),
        ("\u{41c}\u{41e}\u{41b}", "\u{43c}\u{43e}\u{43b}", true),
    ] {
        assert_eq!(folded(typed) == folded(name), same, "{typed:?} {name:?}");
    }
}

// spec: KOW-006
#[test]
fn kow_006_the_exact_name_wins_and_several_are_all_given() {
    let held = items(&["Apfel", "\u{c4}pfel", "Milk", "Oat\u{200b}milk"]);
    assert_eq!(find(&held, "\u{c4}pfel"), Found::One(&held[1]));
    assert_eq!(find(&held, " Apfel "), Found::One(&held[0]));
    assert_eq!(find(&held, "apfel"), Found::Several(vec![&held[0], &held[1]]));
    assert_eq!(find(&held, "milk"), Found::One(&held[2]));
    assert_eq!(find(&held, "Oatmilk"), Found::One(&held[3]));
    assert_eq!(find(&held, "Bread"), Found::Nothing);
}
