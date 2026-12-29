//! Notifications of an extension (EXT-014): the extension names an item, an urgency and a group and carries no text.
//! The host builds what it shows from its own index of the item (the title and the sender are the envelope's, cut to
//! the limits of NOTIF-012), so a notification can say nothing the list does not. [`ExtNotification`] is what the
//! notification bus takes from a source: the registry key of the source (`<extension id>/<group>`, EXT-043, EXT-044),
//! the place, the sender, the title and the dedup key. Do-not-disturb and the per-source policy are the bus's
//! (`Notifier::post`, NOTIF-004, NOTIF-131); a `High` urgency is the one thing the host adds: it asks the bus not to
//! hold the item for the source's quiet time.
//!
//! `app::wired` turns an [`ExtNotification`] into the bus's `Incoming`: it registers the source (EXT-044, EXT-091) and gives the
//! item the click target of an extension's item (`Target::Extension`, EXT-051).

use super::index::{Index, ItemRef};
use crate::extension::check::Incoming;
use crate::notify::{cut, Place};
use crate::registry::Key;
use shale_source_protocol::{Notify, Urgency};

/// What the notification bus is given for one notification of an extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtNotification {
    /// The source in the registry of notification sources: `<extension id>/<group>`.
    pub source: Key,
    pub item: ItemRef,
    /// The account and the collection the item lies in.
    pub place: Place,
    /// The first author, from the index.
    pub who: Option<String>,
    /// The item's title, from the index.
    pub title: Option<String>,
    /// The bus drops an item whose key it has seen in the last 30 days (NOTIF-003): ids only, never text.
    pub key: String,
    pub urgency: Urgency,
    /// The bus does not hold this one for the source's quiet time (an urgent notification).
    pub immediate: bool,
}

/// The name part of a source key from the extension's group: lower case, `a-z`, `0-9`, `-` and `_`, 48 characters
/// at most; a group that leaves nothing is `notify`.
fn group_name(group: Option<&str>) -> String {
    let name: String = group.unwrap_or("").to_lowercase().chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_' { c } else { '-' }).take(crate::registry::MAX_PART).collect();
    let name = name.trim_start_matches(['-', '_']).to_string();
    if name.is_empty() {
        "notify".to_string()
    } else {
        name
    }
}

fn plain(text: &str) -> Option<String> {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    let clean = cut(&clean);
    (!clean.is_empty()).then_some(clean)
}

/// The notification for `n`, from what the index holds; `None` when the index does not hold the item (the host shows
/// nothing it does not have) or the extension's id is not a valid part of a registry key.
pub fn build(extension: &str, n: &Notify, index: &Index) -> Option<ExtNotification> {
    let (collection, item) = index.find(&n.account, &n.item)?;
    let source = Key::new(extension, &group_name(n.group.as_deref())).ok()?;
    let who = item.envelope.authors.first().and_then(|p| p.name.as_deref().filter(|s| !s.trim().is_empty()).or(p.address.as_deref())).and_then(plain);
    Some(ExtNotification {
        source,
        item: ItemRef { account: n.account.clone(), collection: collection.to_string(), id: n.item.clone() },
        place: Place { account: Some(n.account.clone()), name: cut(collection) },
        who,
        title: plain(&item.envelope.title),
        key: format!("{extension}/{}/{collection}/{}", n.account, n.item),
        urgency: n.urgency.clone(),
        immediate: n.urgency == Urgency::High,
    })
}

/// Goes through what the host drained from an extension in the order it came: a `changes` batch is applied to the
/// index first, so a notification that follows its batch finds the item. Returns the notifications; a progress
/// notification is for [`Tasks`](super::tasks::Tasks).
pub fn notifications(extension: &str, incoming: &[Incoming], index: &mut Index) -> Vec<ExtNotification> {
    let mut out = Vec::new();
    for i in incoming {
        match i {
            Incoming::Changes(c) => index.apply(c),
            Incoming::Notify(n) => out.extend(build(extension, n, index)),
            // the rooms of a chat add-on are searched while it is stopped; the timelines and the other notices are the chat's (EXT-177)
            Incoming::ChatRooms(rooms) => index.apply(&crate::extension::chat::rooms_index_changes(rooms)),
            Incoming::Progress(_) | Incoming::Timeline(_) | Incoming::Chat(_) | Incoming::Forge(_) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::services::testkit::{host, invoke};
    use shale_source_protocol::framing::Message;
    use shale_source_protocol::{methods, Changes, Envelope, Family, Item, Person};

    fn item(id: &str, title: &str, author: Option<Person>) -> Item {
        Item { id: id.into(), collection: "queue".into(), family: Family::Ticket, envelope: Envelope { title: title.into(), authors: author.into_iter().collect(), ..Envelope::default() }, body: None, attachments: vec![], payload: None }
    }

    fn notify(item: &str, urgency: Urgency, group: Option<&str>) -> Notify {
        Notify { account: "a".into(), item: item.into(), urgency, group: group.map(str::to_string) }
    }

    // spec: EXT-014
    #[test]
    fn ext_014_a_notification_shows_what_the_index_holds_and_nothing_the_extension_sent() {
        let mut ix = Index::new();
        let ann = Person { name: Some("Ann".into()), address: Some("ann@example.org".into()) };
        ix.apply(&Changes {
            account: "a".into(),
            collection: "queue".into(),
            upserts: vec![item("t1", "Printer\u{7} broken", Some(ann)), item("t2", &"long ".repeat(40), Some(Person { name: None, address: Some("bob@example.org".into()) })), item("t3", "", None)],
            ..Changes::default()
        });
        let n = build("zammad", &notify("t1", Urgency::High, Some("Open Tickets")), &ix).unwrap();
        assert_eq!(n.source.as_str(), "zammad/open-tickets");
        assert_eq!((n.title.as_deref(), n.who.as_deref()), (Some("Printer broken"), Some("Ann")), "control characters are dropped, the name comes before the address");
        assert_eq!(n.place, Place { account: Some("a".into()), name: "queue".into() });
        assert_eq!(n.key, "zammad/a/queue/t1");
        assert_eq!(n.item, ItemRef { account: "a".into(), collection: "queue".into(), id: "t1".into() });
        assert!(n.immediate && n.urgency == Urgency::High);
        let long = build("zammad", &notify("t2", Urgency::Normal, None), &ix).unwrap();
        assert_eq!(long.source.as_str(), "zammad/notify");
        assert!(long.title.as_deref().unwrap().chars().count() <= crate::notify::MAX_TEXT, "NOTIF-012");
        assert_eq!((long.who.as_deref(), long.immediate), (Some("bob@example.org"), false));
        let bare = build("zammad", &notify("t3", Urgency::Low, Some("!!")), &ix).unwrap();
        assert_eq!((bare.title, bare.who, bare.source.as_str()), (None, None, "zammad/notify"));
        // an item the index does not hold, and an extension id that is no key part, give nothing
        assert!(build("zammad", &notify("zz", Urgency::High, None), &ix).is_none());
        assert!(build("Bad Id", &notify("t1", Urgency::High, None), &ix).is_none());
    }

    // spec: EXT-014
    #[test]
    fn ext_014_what_the_host_drains_is_applied_in_order_so_a_notification_finds_its_batch() {
        let batch = Changes { account: "a".into(), collection: "queue".into(), upserts: vec![item("t1", "Printer", None)], new_token: Some("t".into()), ..Changes::default() };
        let sent = vec![Message::notification(methods::NOTIFY, notify("t1", Urgency::Normal, None)), Message::notification(methods::CHANGES, &batch), Message::notification(methods::NOTIFY, notify("t1", Urgency::Normal, Some("g")))];
        let (h, _rx) = host("zammad", None, sent);
        h.allow_account("a");
        invoke(&h);
        let drained = h.drain();
        assert_eq!(drained.len(), 3);
        let mut ix = Index::new();
        let got = notifications("zammad", &drained, &mut ix);
        // the first notification came before its batch, so the index did not hold the item yet
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].source.as_str(), "zammad/g");
        assert_eq!(ix.token("a", "queue"), Some("t"));
        assert!(notifications("zammad", &[Incoming::Progress(shale_source_protocol::TaskProgress { key: "k".into(), label: "l".into(), step: None, cancellable: false })], &mut ix).is_empty());
    }

    // spec: EXT-005, EXT-014, EXT-021
    #[test]
    fn ext_005_changes_and_notifications_of_a_foreign_account_are_dropped_before_the_index_or_the_bus() {
        let foreign = Changes { account: "other".into(), collection: "queue".into(), upserts: vec![item("t9", "Theirs", None)], ..Changes::default() };
        let sent = vec![Message::notification(methods::CHANGES, &foreign), Message::notification(methods::NOTIFY, Notify { account: "other".into(), item: "t9".into(), urgency: Urgency::High, group: None })];
        let (h, _rx) = host("zammad", None, sent);
        h.allow_account("a");
        invoke(&h);
        let drained = h.drain();
        assert!(drained.is_empty() && h.dropped() == 2, "{drained:?}");
        let mut ix = Index::new();
        assert!(notifications("zammad", &drained, &mut ix).is_empty() && ix.len() == 0);
    }
}
