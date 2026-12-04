//! The room list of an account: the rooms as the source delivered them, and the tree the sidebar
//! and the start of a chat tab show (CHAT-103).

use super::notify::{badge, Badge, NotifyMode};
use super::{RoomDiff, RoomKind, RoomSummary};

/// The rooms of one account, the most recently active first.
#[derive(Clone, Debug, Default)]
pub struct RoomList {
    rooms: Vec<RoomSummary>,
    /// the first list has arrived (an empty list is not the same as "not here yet")
    pub loaded: bool,
}

/// One group of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub rooms: Vec<String>,
    /// the unread messages of the rooms of the group that count by their settings (CHAT-171): a
    /// muted room adds nothing
    pub badge: Badge,
}

impl RoomList {
    pub fn apply(&mut self, diffs: Vec<RoomDiff>) {
        for d in diffs {
            match d {
                RoomDiff::Reset(rooms) => {
                    self.rooms = rooms;
                    self.loaded = true;
                }
                RoomDiff::Upsert(r) => {
                    match self.rooms.iter_mut().find(|x| x.id == r.id) {
                        Some(x) => *x = r,
                        None => self.rooms.push(r),
                    }
                    self.loaded = true;
                }
            }
        }
        // stable: rooms of the same second stay as they were
        self.rooms.sort_by_key(|r| std::cmp::Reverse(r.last_activity));
    }

    /// What the whole account has unread, by the rooms' settings (CHAT-171); a room of two spaces
    /// counts once.
    pub fn badge(&self) -> Badge {
        self.rooms.iter().fold(Badge::default(), |b, r| b.add(badge(r)))
    }

    pub fn get(&self, id: &str) -> Option<&RoomSummary> {
        self.rooms.iter().find(|r| r.id == id)
    }

    /// The tree (CHAT-103, CHAT-541): first **Unread**, the rooms and direct messages that are not muted and whose badge counts
    /// something, then **Favourites**, the other ones that carry the `m.favourite` tag; then every space with its rooms (a room
    /// of two spaces is in both), then the direct messages, then the rooms that are in no space. A room is shown once: one of
    /// the top groups is not repeated in its space, the direct messages or the rooms. Spaces by name (an empty space stays),
    /// rooms by activity; a group with no room (but a space) is left out.
    ///
    /// Only the rooms whose name has `query` in it (CHAT-160): upper and lower case and accents do not matter, in the top
    /// groups too. A space whose name matches keeps all its rooms that are not above; otherwise it shows the rooms that
    /// match and is left out when none does. Nothing typed: the whole tree.
    pub fn tree(&self, query: &str) -> Vec<Group> {
        let q = fold(query.trim());
        let hit = |r: &RoomSummary| q.is_empty() || fold(&r.name).contains(&q);
        let mut spaces: Vec<&RoomSummary> = self.rooms.iter().filter(|r| r.kind == RoomKind::Space).collect();
        spaces.sort_by_key(|s| s.name.to_lowercase());
        let group = |title: &str, rooms: Vec<&RoomSummary>| Group { title: title.into(), badge: rooms.iter().fold(Badge::default(), |b, r| b.add(badge(r))), rooms: rooms.iter().map(|r| r.id.clone()).collect() };
        let mut out = vec![];
        // the top groups: what is not a space, by what it says; whether a room is in them does not depend on the search, so a room
        // that the search leaves out of them is not shown in its space either
        let unread = |r: &RoomSummary| r.kind != RoomKind::Space && r.notify != NotifyMode::Mute && !badge(r).is_empty();
        let favourite = |r: &RoomSummary| r.kind != RoomKind::Space && r.favourite && !unread(r);
        let ups: Vec<&RoomSummary> = self.rooms.iter().filter(|r| unread(r) && hit(r)).collect();
        if !ups.is_empty() {
            out.push(group("Unread", ups));
        }
        let favs: Vec<&RoomSummary> = self.rooms.iter().filter(|r| favourite(r) && hit(r)).collect();
        if !favs.is_empty() {
            out.push(group("Favourites", favs));
        }
        let below = |r: &RoomSummary| !unread(r) && !r.favourite;
        let mut in_space = std::collections::HashSet::new();
        for s in spaces {
            let all: Vec<&RoomSummary> = self.rooms.iter().filter(|r| r.kind == RoomKind::Room && s.children.contains(&r.id)).collect();
            in_space.extend(all.iter().map(|r| r.id.clone()));
            let named = hit(s);
            let kids: Vec<&RoomSummary> = all.into_iter().filter(|r| below(r) && (named || hit(r))).collect();
            if named || !kids.is_empty() {
                out.push(group(&s.name, kids));
            }
        }
        let dms: Vec<&RoomSummary> = self.rooms.iter().filter(|r| r.kind == RoomKind::Direct && below(r) && hit(r)).collect();
        if !dms.is_empty() {
            out.push(group("Direct messages", dms));
        }
        let rest: Vec<&RoomSummary> = self.rooms.iter().filter(|r| r.kind == RoomKind::Room && !in_space.contains(&r.id) && below(r) && hit(r)).collect();
        if !rest.is_empty() {
            out.push(group("Rooms", rest));
        }
        out
    }
}

/// Lower case without accents, to compare names ("Café" and "cafe" are one).
pub(crate) fn fold(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfd().filter(|c| !unicode_normalization::char::is_combining_mark(*c)).flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
pub(crate) fn room(id: &str, name: &str, kind: RoomKind, last_activity: i64) -> RoomSummary {
    RoomSummary {
        id: id.into(),
        name: name.into(),
        kind,
        topic: String::new(),
        children: vec![],
        unread: 0,
        mentions: 0,
        notify: Default::default(),
        favourite: false,
        encryption: super::Encryption::Plain,
        members: 3,
        last_activity,
        last_message: String::new(),
        avatar: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-103
    #[test]
    fn diffs_reset_and_upsert_keep_the_list_by_activity() {
        let mut l = RoomList::default();
        assert!(!l.loaded);
        l.apply(vec![RoomDiff::Reset(vec![room("!a", "A", RoomKind::Room, 10), room("!b", "B", RoomKind::Room, 30)])]);
        assert!(l.loaded);
        assert_eq!(l.rooms.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["!b", "!a"]);
        let mut a = room("!a", "A renamed", RoomKind::Room, 50);
        a.unread = 3;
        l.apply(vec![RoomDiff::Upsert(a), RoomDiff::Upsert(room("!c", "C", RoomKind::Direct, 40))]);
        assert_eq!(l.rooms.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["!a", "!c", "!b"]);
        assert_eq!(l.get("!a").map(|r| r.name.as_str()), Some("A renamed"));
        assert_eq!(l.get("!a").map(|r| r.unread), Some(3));
        l.apply(vec![RoomDiff::Reset(vec![room("!b", "B", RoomKind::Room, 30)])]);
        assert_eq!(l.rooms.len(), 1, "a room that is gone is left out of the next list");
        l.apply(vec![RoomDiff::Reset(vec![])]);
        assert!(l.loaded && l.rooms.is_empty(), "an empty list that arrived is loaded");
    }

    // spec: CHAT-103, CHAT-171, CHAT-541
    #[test]
    fn the_tree_has_spaces_with_their_rooms_then_direct_messages_then_the_rest() {
        let mut work = room("!work", "work", RoomKind::Space, 1);
        work.children = vec!["!dev".into(), "!ops".into(), "!gone".into()];
        let mut fun = room("!fun", "Fun", RoomKind::Space, 2);
        fun.children = vec!["!ops".into()];
        let empty = room("!empty", "Zzz", RoomKind::Space, 3);
        let mut dev = room("!dev", "Dev", RoomKind::Room, 100);
        dev.unread = 2;
        let mut l = RoomList::default();
        l.apply(vec![RoomDiff::Reset(vec![work, fun, empty, dev, room("!ops", "Ops", RoomKind::Room, 200), room("!ben", "Ben", RoomKind::Direct, 150), room("!misc", "Misc", RoomKind::Room, 5)])]);
        let tree = l.tree("");
        let shape: Vec<(&str, Vec<&str>)> = tree.iter().map(|g| (g.title.as_str(), g.rooms.iter().map(String::as_str).collect())).collect();
        // (Dev has unread messages: it is in the Unread group on top and in no space, CHAT-541)
        assert_eq!(shape, [("Unread", vec!["!dev"]), ("Fun", vec!["!ops"]), ("work", vec!["!ops"]), ("Zzz", vec![]), ("Direct messages", vec!["!ben"]), ("Rooms", vec!["!misc"])]);
        assert_eq!(tree[0].badge.count, 2);
        assert!(RoomList::default().tree("").is_empty());
    }

    // spec: CHAT-171, CHAT-541
    #[test]
    fn muted_rooms_add_nothing_to_their_groups_or_the_account() {
        use crate::chat::notify::{Badge, NotifyMode};
        let counted = |id: &str, kind, unread, mentions, notify| RoomSummary { unread, mentions, notify, ..room(id, id, kind, 1) };
        let mut work = room("!work", "work", RoomKind::Space, 1);
        work.children = vec!["!all".into(), "!muted".into(), "!men".into()];
        let mut l = RoomList::default();
        l.apply(vec![RoomDiff::Reset(vec![
            work,
            counted("!all", RoomKind::Room, 3, 1, NotifyMode::All),
            counted("!muted", RoomKind::Room, 8, 2, NotifyMode::Mute),
            counted("!men", RoomKind::Room, 5, 1, NotifyMode::Mentions),
            counted("!dm", RoomKind::Direct, 2, 0, NotifyMode::All),
            counted("!dm-muted", RoomKind::Direct, 4, 0, NotifyMode::Mute),
        ])]);
        let tree = l.tree("");
        let titles: Vec<&str> = tree.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(titles, ["Unread", "work", "Direct messages"]);
        assert_eq!(tree[0].badge, Badge { count: 6, mentions: 2 }, "the unread rooms by their settings: all 3, the mentions-only one its mention, the direct message 2");
        assert_eq!((tree[1].rooms.as_slice(), tree[1].badge), (["!muted".to_string()].as_slice(), Badge::default()), "the muted room adds nothing to its space");
        assert_eq!((tree[2].rooms.as_slice(), tree[2].badge), (["!dm-muted".to_string()].as_slice(), Badge::default()));
        assert_eq!(l.badge(), Badge { count: 6, mentions: 2 }, "the account: a muted room is not in it, a space has no count");
        assert!(RoomList::default().badge().is_empty());
    }

    fn shape(l: &RoomList, query: &str) -> Vec<(String, Vec<String>)> {
        l.tree(query).into_iter().map(|g| (g.title, g.rooms)).collect()
    }

    fn listed(rooms: Vec<RoomSummary>) -> RoomList {
        let mut l = RoomList::default();
        l.apply(vec![RoomDiff::Reset(rooms)]);
        l
    }

    fn pair(title: &str, rooms: &[&str]) -> (String, Vec<String>) {
        (title.to_string(), rooms.iter().map(|r| r.to_string()).collect())
    }

    // spec: CHAT-541
    #[test]
    fn chat_541_unread_and_favourites_are_on_top_and_a_room_is_shown_once() {
        use crate::chat::notify::{Badge, NotifyMode};
        let with = |id: &str, kind, activity, unread, mentions, notify, favourite| RoomSummary { unread, mentions, notify, favourite, ..room(id, id, kind, activity) };
        let mut work = with("!work", RoomKind::Space, 1, 9, 0, NotifyMode::All, true);
        work.children = ["!all", "!muted", "!quiet", "!men", "!fu", "!fav", "!favmuted"].iter().map(|s| s.to_string()).collect();
        let l = listed(vec![
            work,
            with("!all", RoomKind::Room, 50, 3, 0, NotifyMode::All, false),
            with("!muted", RoomKind::Room, 60, 8, 2, NotifyMode::Mute, false),
            with("!quiet", RoomKind::Room, 40, 5, 0, NotifyMode::Mentions, false),
            with("!men", RoomKind::Room, 30, 5, 1, NotifyMode::Mentions, false),
            with("!fu", RoomKind::Room, 20, 1, 0, NotifyMode::All, true),
            with("!fav", RoomKind::Room, 70, 0, 0, NotifyMode::All, true),
            with("!favmuted", RoomKind::Room, 10, 4, 0, NotifyMode::Mute, true),
            with("!dm", RoomKind::Direct, 80, 2, 0, NotifyMode::All, false),
            with("!favdm", RoomKind::Direct, 5, 0, 0, NotifyMode::All, true),
            with("!plain", RoomKind::Room, 3, 0, 0, NotifyMode::All, false),
        ]);
        assert_eq!(
            shape(&l, ""),
            [
                pair("Unread", &["!dm", "!all", "!men", "!fu"]),
                pair("Favourites", &["!fav", "!favmuted", "!favdm"]),
                // a muted room and a mentions-only room without a mention stay where they were
                pair("!work", &["!muted", "!quiet"]),
                // (no direct messages are left: no group)
                pair("Rooms", &["!plain"]),
            ],
            "by activity inside each group; a space is in neither top group, whatever it has; the unread favourite is in Unread only"
        );
        let tree = l.tree("");
        assert_eq!(tree[0].badge, Badge { count: 7, mentions: 1 }, "the badge of the rooms it shows");
        assert!(tree[1].badge.is_empty(), "a muted favourite adds nothing");
        assert_eq!(tree.iter().fold(Badge::default(), |b, g| b.add(g.badge)), l.badge(), "the account's badge is the sum of the groups, as before");
        let shown: Vec<&String> = tree.iter().flat_map(|g| g.rooms.iter()).collect();
        assert_eq!(shown.len(), 10, "every room once: {shown:?}");
    }

    // spec: CHAT-541
    #[test]
    fn chat_541_an_unread_favourite_goes_back_to_favourites_once_it_is_read_or_muted() {
        use crate::chat::notify::NotifyMode;
        let fav = |unread, notify| RoomSummary { unread, notify, favourite: true, ..room("!f", "F", RoomKind::Room, 5) };
        let mut l = listed(vec![fav(2, NotifyMode::All)]);
        assert_eq!(shape(&l, ""), [pair("Unread", &["!f"])]);
        l.apply(vec![RoomDiff::Upsert(fav(0, NotifyMode::All))]);
        assert_eq!(shape(&l, ""), [pair("Favourites", &["!f"])], "read");
        l.apply(vec![RoomDiff::Upsert(fav(2, NotifyMode::Mute))]);
        assert_eq!(shape(&l, ""), [pair("Favourites", &["!f"])], "muted");
        l.apply(vec![RoomDiff::Upsert(RoomSummary { favourite: false, ..fav(0, NotifyMode::All) })]);
        assert_eq!(shape(&l, ""), [pair("Rooms", &["!f"])], "the tag is gone");
    }

    // spec: CHAT-541, CHAT-103
    #[test]
    fn chat_541_a_space_keeps_its_heading_when_all_its_rooms_moved_up() {
        let mut space = room("!s", "Space", RoomKind::Space, 1);
        space.children = vec!["!f".into(), "!u".into()];
        let l = listed(vec![space, RoomSummary { favourite: true, ..room("!f", "F", RoomKind::Room, 5) }, RoomSummary { unread: 1, ..room("!u", "U", RoomKind::Room, 6) }]);
        assert_eq!(shape(&l, ""), [pair("Unread", &["!u"]), pair("Favourites", &["!f"]), pair("Space", &[])]);
    }

    // spec: CHAT-541, CHAT-160
    #[test]
    fn chat_541_the_search_filters_the_top_groups_by_the_rooms_name_too() {
        let mut space = room("!s", "S", RoomKind::Space, 1);
        space.children = vec!["!a".into(), "!c".into()];
        let l = listed(vec![space, RoomSummary { unread: 1, ..room("!a", "Alpha", RoomKind::Room, 9) }, RoomSummary { favourite: true, ..room("!b", "Beta", RoomKind::Room, 8) }, room("!c", "Alphabet", RoomKind::Room, 7)]);
        assert_eq!(shape(&l, ""), [pair("Unread", &["!a"]), pair("Favourites", &["!b"]), pair("S", &["!c"])]);
        assert_eq!(shape(&l, "ALP"), [pair("Unread", &["!a"]), pair("S", &["!c"])], "Alpha is shown once, in Unread; a group with no match is left out");
        assert_eq!(shape(&l, "bet"), [pair("Favourites", &["!b"]), pair("S", &["!c"])]);
        assert!(shape(&l, "zzz").is_empty());
    }

    // spec: CHAT-160
    #[test]
    fn the_filter_ignores_case_and_accents_and_keeps_the_rooms_of_a_matching_space() {
        let mut work = room("!work", "Arbeit", RoomKind::Space, 1);
        work.children = vec!["!dev".into(), "!cafe".into()];
        let mut l = RoomList::default();
        l.apply(vec![RoomDiff::Reset(vec![work, room("!dev", "Development", RoomKind::Room, 9), room("!cafe", "Café Plaudern", RoomKind::Room, 8), room("!ben", "Bénédicte", RoomKind::Direct, 7), room("!misc", "Misc", RoomKind::Room, 5)])]);
        let shape = |q: &str| -> Vec<(String, Vec<String>)> { l.tree(q).into_iter().map(|g| (g.title, g.rooms)).collect() };
        assert_eq!(shape("").len(), 3, "nothing typed: everything");
        assert_eq!(shape("CAFE"), [("Arbeit".to_string(), vec!["!cafe".to_string()])], "a child matches: its space stays, with the matching rooms only");
        assert_eq!(shape("benedicte"), [("Direct messages".to_string(), vec!["!ben".to_string()])]);
        assert_eq!(shape("  arb ")[0].1.len(), 2, "the space matches: all its rooms");
        assert_eq!(shape("mis"), [("Rooms".to_string(), vec!["!misc".to_string()])]);
        assert!(shape("zzz").is_empty());
    }
}
