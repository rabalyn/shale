//! Groups of elements, for any format that says which groups each element is in (DRAW-024).
//!
//! An item's groups are listed from the innermost to the outermost. The *entered* group is the one
//! a person has gone into with a double-click; a click then takes the next group inside it.
//! Nothing here knows a file format.

/// One element and the groups it is in, innermost first.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub id: String,
    pub groups: Vec<String>,
}

/// The group that a click on an item with these groups takes, or `None` for the item alone.
pub fn level<'a>(groups: &'a [String], entered: Option<&str>) -> Option<&'a str> {
    let at = entered.and_then(|g| groups.iter().position(|x| x == g));
    match at {
        Some(i) => i.checked_sub(1).map(|j| groups[j].as_str()),
        None => groups.last().map(String::as_str),
    }
}

/// `entered` while it still holds `id`, else none: a click outside leaves the group.
pub fn still_entered<'a>(members: &[Member], id: &str, entered: Option<&'a str>) -> Option<&'a str> {
    entered.filter(|g| members.iter().any(|m| m.id == id && m.groups.iter().any(|x| x == g)))
}

/// The ids that go with `id`: its group at the current level, or itself.
pub fn unit(members: &[Member], id: &str, entered: Option<&str>) -> Vec<String> {
    let entered = still_entered(members, id, entered);
    let found = members.iter().find(|m| m.id == id).and_then(|m| level(&m.groups, entered));
    match found {
        Some(group) => members.iter().filter(|m| m.groups.iter().any(|g| g == group)).map(|m| m.id.clone()).collect(),
        None => vec![id.to_string()],
    }
}

/// The units of all of `ids`, without repeats, in the order of the members.
pub fn expand(members: &[Member], ids: &[String], entered: Option<&str>) -> Vec<String> {
    let all: std::collections::HashSet<String> = ids.iter().flat_map(|id| unit(members, id, entered)).collect();
    members.iter().filter(|m| all.contains(&m.id)).map(|m| m.id.clone()).collect()
}

/// The group a double-click on `id` goes into, if the item is grouped at the current level.
pub fn enter(members: &[Member], id: &str, entered: Option<&str>) -> Option<String> {
    let entered = still_entered(members, id, entered);
    members.iter().find(|m| m.id == id).and_then(|m| level(&m.groups, entered)).map(str::to_string)
}

/// Whether `ids` are exactly one group at the current level.
pub fn is_one_group(members: &[Member], ids: &[String], entered: Option<&str>) -> bool {
    let Some(first) = ids.first() else { return false };
    let mut found = unit(members, first, entered);
    let mut ids = ids.to_vec();
    found.sort();
    ids.sort();
    found.len() > 1 && found == ids
}

/// Puts an item into the new group `new`: inside the entered group, else outermost.
pub fn add_group(groups: &mut Vec<String>, new: &str, entered: Option<&str>) {
    let at = entered.and_then(|g| groups.iter().position(|x| x == g)).unwrap_or(groups.len());
    groups.insert(at, new.to_string());
}

/// The same groups under new names, so that a copy is not part of its original's groups.
/// `renames` is shared by all items of one copy.
pub fn renamed(groups: &[String], renames: &mut std::collections::HashMap<String, String>, mut new_name: impl FnMut() -> String) -> Vec<String> {
    groups.iter().map(|g| renames.entry(g.clone()).or_insert_with(&mut new_name).clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str, groups: &[&str]) -> Member {
        Member { id: id.into(), groups: groups.iter().map(|g| g.to_string()).collect() }
    }

    /// a and b in `in`, which with c is in `out`; d alone.
    fn nested() -> Vec<Member> {
        vec![member("a", &["in", "out"]), member("b", &["in", "out"]), member("c", &["out"]), member("d", &[])]
    }

    #[test]
    fn draw_024_a_click_takes_the_outermost_group_and_an_entered_group_the_next_one_inside() {
        let m = nested();
        assert_eq!(unit(&m, "a", None), ["a", "b", "c"]);
        assert_eq!(unit(&m, "a", Some("out")), ["a", "b"]);
        assert_eq!(unit(&m, "a", Some("in")), ["a"]);
        assert_eq!(unit(&m, "c", Some("out")), ["c"]);
        assert_eq!(unit(&m, "d", None), ["d"]);
        // outside the entered group the whole group of what was clicked
        assert_eq!(unit(&m, "a", Some("other")), ["a", "b", "c"]);
        assert_eq!(enter(&m, "a", None).as_deref(), Some("out"));
        assert_eq!(enter(&m, "a", Some("out")).as_deref(), Some("in"));
        assert_eq!(enter(&m, "a", Some("in")), None);
        assert_eq!(enter(&m, "d", None), None);
    }

    #[test]
    fn draw_024_a_selection_grows_to_whole_groups_in_the_order_of_the_scene() {
        let m = nested();
        assert_eq!(expand(&m, &["d".into(), "b".into()], None), ["a", "b", "c", "d"]);
        assert!(is_one_group(&m, &["c".into(), "b".into(), "a".into()], None));
        assert!(!is_one_group(&m, &["c".into(), "b".into()], None));
        assert!(!is_one_group(&m, &["d".into()], None));
        assert!(!is_one_group(&m, &[], None));
    }

    #[test]
    fn draw_024_a_new_group_goes_outermost_or_inside_the_entered_one_and_copies_get_new_names() {
        let mut g = vec!["in".to_string(), "out".to_string()];
        add_group(&mut g, "n", None);
        assert_eq!(g, ["in", "out", "n"]);
        add_group(&mut g, "m", Some("out"));
        assert_eq!(g, ["in", "m", "out", "n"]);
        let mut renames = std::collections::HashMap::new();
        let mut n = 0;
        let mut name = || {
            n += 1;
            format!("g{n}")
        };
        let first = renamed(&["in".into(), "out".into()], &mut renames, &mut name);
        let second = renamed(&["out".into()], &mut renames, &mut name);
        assert_eq!(first, ["g1", "g2"]);
        assert_eq!(second, ["g2"]);
    }
}
