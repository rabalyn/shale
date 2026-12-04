//! What the host draws for an extension without running its code (EXT-017): the family views, the generic list row
//! and detail an unknown family still gets, and the declarative panels (lists, text, buttons, fields). The UI draws
//! these models with its own widgets, keymap and theme; an extension never draws and never gets a webview. Here are
//! the models and what a press or a selection becomes: an `invoke` to the extension.

use serde_json::{json, Map, Value};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{Family, FieldKind, InvokeParams, Item, Panel, PanelNode, Payload, Person};
use std::collections::BTreeMap;

/// The view the host draws an item in (ADR-0056, decision 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    Message,
    Event,
    Contact,
    Conversation,
    Post,
    Ticket,
    Document,
    /// No family view: the generic list, detail, search and notifications.
    Generic,
}

/// The view of a family; a family this version does not know (and `other`) is generic.
pub fn view_for(family: &Family) -> ViewKind {
    match family {
        Family::Rfc5322 => ViewKind::Message,
        Family::Icalendar => ViewKind::Event,
        Family::Vcard => ViewKind::Contact,
        Family::Post => ViewKind::Post,
        Family::ChatEvent => ViewKind::Conversation,
        Family::Ticket => ViewKind::Ticket,
        Family::Document => ViewKind::Document,
        Family::Generic | Family::Other(_) => ViewKind::Generic,
    }
}

/// A row of a list, the same for every family (EXT-017: an unknown family still gets a list).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub title: String,
    /// The authors, by name or address.
    pub subtitle: String,
    pub snippet: String,
    /// Milliseconds: when the item was last updated, else created, else starts.
    pub time: Option<i64>,
    pub flags: Vec<String>,
}

fn person(p: &Person) -> Option<&str> {
    p.name.as_deref().filter(|n| !n.trim().is_empty()).or(p.address.as_deref()).filter(|n| !n.trim().is_empty())
}

pub fn row(item: &Item) -> Row {
    let e = &item.envelope;
    let t = &e.times;
    Row { title: e.title.clone(), subtitle: e.authors.iter().filter_map(person).collect::<Vec<_>>().join(", "), snippet: e.snippet.clone(), time: t.updated.or(t.created).or(t.start), flags: e.flags.clone() }
}

/// The most key and value lines the generic detail takes from a payload.
pub const MAX_DETAIL: usize = 50;

/// The generic detail of an item: the envelope's lines, then the scalar entries of a JSON payload (a ticket, a post, an
/// unknown family) by key. Nothing here is a family's own layout.
pub fn detail(item: &Item) -> Vec<(String, String)> {
    let e = &item.envelope;
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |k: &str, v: String| {
        if !v.trim().is_empty() {
            out.push((k.to_string(), v));
        }
    };
    add("Title", e.title.clone());
    add("From", e.authors.iter().filter_map(person).collect::<Vec<_>>().join(", "));
    add("With", e.participants.iter().filter_map(person).collect::<Vec<_>>().join(", "));
    add("Tags", e.tags.join(", "));
    add("Flags", e.flags.join(", "));
    let json = match &item.payload {
        Some(Payload::Post(v) | Payload::ChatEvent(v) | Payload::Ticket(v) | Payload::Other(v)) => Some(v),
        _ => None,
    };
    let mut keys: BTreeMap<&str, String> = BTreeMap::new();
    for (k, v) in json.and_then(Value::as_object).into_iter().flatten() {
        match v {
            Value::String(s) => keys.insert(k, s.clone()),
            Value::Number(n) => keys.insert(k, n.to_string()),
            Value::Bool(b) => keys.insert(k, b.to_string()),
            _ => None,
        };
    }
    for (k, v) in keys.into_iter().take(MAX_DETAIL) {
        add(k, v);
    }
    out
}

/// A panel and what the person has typed into its fields.
#[derive(Debug)]
pub struct PanelState {
    panel: Panel,
    values: BTreeMap<String, String>,
}

fn collect_fields<'a>(nodes: &'a [PanelNode], out: &mut Vec<(&'a str, &'a FieldKind, &'a str)>) {
    for n in nodes {
        match n {
            PanelNode::Field { id, kind, value, .. } => out.push((id.as_str(), kind, value.as_deref().unwrap_or(""))),
            PanelNode::Group { nodes, .. } => collect_fields(nodes, out),
            _ => {}
        }
    }
}

fn has_button(nodes: &[PanelNode], button: &str) -> Option<String> {
    nodes.iter().find_map(|n| match n {
        PanelNode::Button { id, action, .. } if id == button => Some(action.clone().unwrap_or_else(|| id.clone())),
        PanelNode::Group { nodes, .. } => has_button(nodes, button),
        _ => None,
    })
}

fn has_item(nodes: &[PanelNode], list: &str, item: &str) -> bool {
    nodes.iter().any(|n| match n {
        PanelNode::List { id, items, .. } => id == list && items.iter().any(|i| i.id == item),
        PanelNode::Group { nodes, .. } => has_item(nodes, list, item),
        _ => false,
    })
}

impl PanelState {
    /// A panel the extension described; one that fails the checks (sizes, depth) is refused.
    pub fn new(panel: Panel) -> Result<PanelState, String> {
        panel.validate().map_err(|e| e.to_string())?;
        let mut fields = Vec::new();
        collect_fields(&panel.nodes, &mut fields);
        let values = fields.into_iter().map(|(id, _, v)| (id.to_string(), v.to_string())).collect();
        Ok(PanelState { panel, values })
    }

    /// The panel an extension sent as the result of a request.
    pub fn from_value(value: &Value) -> Result<PanelState, String> {
        PanelState::new(serde_json::from_value(value.clone()).map_err(|e| format!("not a panel: {e}"))?)
    }

    pub fn panel(&self) -> &Panel {
        &self.panel
    }

    /// What the person typed into field `id`; a field that is not in the panel is refused.
    pub fn set(&mut self, id: &str, text: &str) -> Result<(), String> {
        match self.values.get_mut(id) {
            Some(v) => {
                *v = text.chars().take(shale_source_protocol::validate::MAX_TEXT).collect();
                Ok(())
            }
            None => Err(format!("the panel has no field {id:?}")),
        }
    }

    /// The `invoke` a press of `button` sends: the button's action (its id when it names none) with the panel's id and the
    /// values of every field (a checkbox as a flag, a number as a number). A number that is none is refused.
    pub fn press(&self, account: &str, button: &str) -> Result<InvokeParams, String> {
        let action = has_button(&self.panel.nodes, button).ok_or_else(|| format!("the panel has no button {button:?}"))?;
        let mut fields = Vec::new();
        collect_fields(&self.panel.nodes, &mut fields);
        let mut values = Map::new();
        for (id, kind, _) in fields {
            let text = self.values.get(id).map(String::as_str).unwrap_or("");
            let v = match kind {
                FieldKind::Checkbox => json!(text == "true"),
                FieldKind::Number if text.trim().is_empty() => Value::Null,
                FieldKind::Number => {
                    let n = text.trim().parse::<f64>().ok().filter(|n| n.is_finite()).ok_or_else(|| format!("{id} must be a number"))?;
                    json!(n)
                }
                _ => json!(text),
            };
            values.insert(id.to_string(), v);
        }
        Ok(InvokeParams { account: account.to_string(), action, items: vec![], params: json!({"panel": self.panel.id, "values": values}), record: None })
    }

    /// The `invoke` that tells the extension the person chose an entry of one of the panel's lists.
    pub fn select(&self, account: &str, list: &str, item: &str) -> Result<InvokeParams, String> {
        if !has_item(&self.panel.nodes, list, item) {
            return Err(format!("the panel has no entry {item:?} in {list:?}"));
        }
        Ok(InvokeParams { account: account.to_string(), action: "panel_select".into(), items: vec![item.to_string()], params: json!({"panel": self.panel.id, "list": list}), record: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shale_source_protocol::{Envelope, PanelListItem, Times};

    fn item(family: Family, payload: Option<Payload>) -> Item {
        Item {
            id: "1".into(),
            collection: "c".into(),
            family,
            envelope: Envelope {
                title: "Printer broken".into(),
                authors: vec![Person { name: Some("Ann".into()), address: Some("a@x.org".into()) }, Person { name: None, address: Some("b@x.org".into()) }, Person::default()],
                tags: vec!["it".into()],
                flags: vec!["unread".into()],
                snippet: "It does not print".into(),
                times: Times { created: Some(1), updated: None, ..Times::default() },
                ..Envelope::default()
            },
            body: None,
            attachments: vec![],
            payload,
        }
    }

    // spec: EXT-017
    #[test]
    fn ext_017_every_family_has_its_view_and_an_unknown_one_is_generic() {
        let all = [
            (Family::Rfc5322, ViewKind::Message),
            (Family::Icalendar, ViewKind::Event),
            (Family::Vcard, ViewKind::Contact),
            (Family::Post, ViewKind::Post),
            (Family::ChatEvent, ViewKind::Conversation),
            (Family::Ticket, ViewKind::Ticket),
            (Family::Document, ViewKind::Document),
            (Family::Generic, ViewKind::Generic),
            (Family::Other("hologram".into()), ViewKind::Generic),
        ];
        for (family, view) in all {
            assert_eq!(view_for(&family), view, "{family:?}");
        }
    }

    // spec: EXT-017
    #[test]
    fn ext_017_an_item_of_an_unknown_family_still_has_a_list_row_and_a_detail() {
        let payload = Payload::Other(json!({"state": "open", "priority": 3, "escalated": false, "nested": {"x": 1}, "list": [1], "none": null, "empty": " "}));
        let it = item(Family::Other("hologram".into()), Some(payload));
        let r = row(&it);
        assert_eq!((r.title.as_str(), r.subtitle.as_str(), r.snippet.as_str(), r.time), ("Printer broken", "Ann, b@x.org", "It does not print", Some(1)));
        assert_eq!(r.flags, ["unread"]);
        let d = detail(&it);
        let lines: Vec<String> = d.iter().map(|(k, v)| format!("{k}={v}")).collect();
        assert_eq!(
            lines,
            ["Title=Printer broken", "From=Ann, b@x.org", "Tags=it", "Flags=unread", "escalated=false", "priority=3", "state=open"],
            "the envelope, then the scalars of the payload by key; nested values and blanks are left out"
        );
        // an item with nothing but an id has a row and a detail with no lines
        let bare = Item { envelope: Envelope::default(), payload: None, ..it };
        assert_eq!((row(&bare).title.as_str(), row(&bare).time), ("", None));
        assert!(detail(&bare).is_empty());
        // a payload that is not JSON (a ticket as text) adds nothing, and the lines are bounded
        let big = Payload::Ticket(Value::Object((0..MAX_DETAIL + 10).map(|i| (format!("k{i:03}"), json!(i))).collect()));
        assert_eq!(detail(&item(Family::Ticket, Some(big))).len(), 4 + MAX_DETAIL);
        assert_eq!(detail(&item(Family::Rfc5322, Some(Payload::Rfc5322("Subject: x".into())))).len(), 4);
    }

    fn panel() -> Panel {
        let field = |id: &str, kind| PanelNode::Field { id: id.into(), label: id.into(), kind, value: None };
        Panel {
            id: "queue".into(),
            title: "Queue".into(),
            nodes: vec![
                PanelNode::Text { text: "Open tickets".into() },
                PanelNode::List { id: "tickets".into(), title: None, items: vec![PanelListItem { id: "7".into(), label: "Seven".into(), detail: None }] },
                field("note", FieldKind::Text),
                PanelNode::Group {
                    title: "More".into(),
                    nodes: vec![field("limit", FieldKind::Number), field("all", FieldKind::Checkbox), PanelNode::Button { id: "go".into(), label: "Go".into(), action: Some("refresh".into()) }, PanelNode::Unknown],
                },
                PanelNode::Button { id: "plain".into(), label: "Plain".into(), action: None },
            ],
        }
    }

    // spec: EXT-017
    #[test]
    fn ext_017_a_press_sends_the_buttons_action_with_the_panels_field_values() {
        let mut p = PanelState::new(panel()).unwrap();
        p.set("note", "hello").unwrap();
        p.set("limit", " 12 ").unwrap();
        p.set("all", "true").unwrap();
        let go = p.press("acct", "go").unwrap();
        assert_eq!((go.account.as_str(), go.action.as_str(), go.items.len()), ("acct", "refresh", 0));
        assert_eq!(go.params, json!({"panel": "queue", "values": {"note": "hello", "limit": 12.0, "all": true}}));
        assert_eq!(p.press("acct", "plain").unwrap().action, "plain", "a button with no action sends its id");
        // an empty number is none; text that is no number is refused; a field or button the panel lacks is refused
        p.set("limit", "").unwrap();
        assert_eq!(p.press("acct", "go").unwrap().params["values"]["limit"], Value::Null);
        p.set("limit", "many").unwrap();
        assert_eq!(p.press("acct", "go").unwrap_err(), "limit must be a number");
        assert!(p.set("nope", "x").is_err() && p.press("acct", "nope").is_err());
        p.set("note", &"x".repeat(shale_source_protocol::validate::MAX_TEXT + 5)).unwrap();
        assert_eq!(p.values["note"].len(), shale_source_protocol::validate::MAX_TEXT, "typed text is bounded");
        assert_eq!(p.panel().id, "queue");
    }

    // spec: EXT-017
    #[test]
    fn ext_017_choosing_a_list_entry_tells_the_extension_and_a_bad_panel_is_refused() {
        let p = PanelState::new(panel()).unwrap();
        let s = p.select("acct", "tickets", "7").unwrap();
        assert_eq!((s.action.as_str(), s.items.as_slice()), ("panel_select", ["7".to_string()].as_slice()));
        assert_eq!(s.params, json!({"panel": "queue", "list": "tickets"}));
        assert!(p.select("acct", "tickets", "8").is_err() && p.select("acct", "other", "7").is_err());
        let v = serde_json::to_value(panel()).unwrap();
        assert!(PanelState::from_value(&v).is_ok());
        assert!(PanelState::from_value(&json!("nope")).unwrap_err().contains("not a panel"));
        assert!(PanelState::from_value(&json!({"id": "", "title": "x"})).is_err());
    }
}
