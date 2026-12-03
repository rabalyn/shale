//! A declarative panel (EXT-017): lists, text, buttons and fields that the host draws with its own widgets, keymap
//! and theme. An extension describes what is there; it never runs drawing code and never gets a webview. A node this
//! version does not know is `Unknown` and is not drawn.

use super::flow::FieldKind;
use crate::validate::{check_id, check_len, check_text, Validate, ValidationError, MAX_ENTRIES, MAX_TEXT};
use serde::{Deserialize, Serialize};

/// The deepest nesting of groups the host draws.
pub const MAX_DEPTH: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelListItem {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// One node of a panel: `{"node": "text", ...}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "node", rename_all = "snake_case")]
pub enum PanelNode {
    Text {
        text: String,
    },
    List {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        items: Vec<PanelListItem>,
    },
    /// Pressing it sends the extension an `invoke` of `action` (the button's id when none is named).
    Button {
        id: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<String>,
    },
    Field {
        id: String,
        label: String,
        kind: FieldKind,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    Group {
        title: String,
        nodes: Vec<PanelNode>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Panel {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub nodes: Vec<PanelNode>,
}

fn node_check(node: &PanelNode, depth: usize, count: &mut usize) -> Result<(), ValidationError> {
    *count += 1;
    check_len("panel.nodes", *count, MAX_ENTRIES)?;
    if depth > MAX_DEPTH {
        return Err(ValidationError { field: "panel.nodes".into(), reason: format!("are nested deeper than {MAX_DEPTH}") });
    }
    match node {
        PanelNode::Text { text } => check_text("panel.text", text, MAX_TEXT * 4),
        PanelNode::List { id, title, items } => {
            check_id("panel.list.id", id)?;
            if let Some(t) = title {
                check_text("panel.list.title", t, MAX_TEXT)?;
            }
            check_len("panel.list.items", items.len(), MAX_ENTRIES)?;
            for i in items {
                check_id("panel.list.item.id", &i.id)?;
                check_text("panel.list.item.label", &i.label, MAX_TEXT)?;
                if let Some(d) = &i.detail {
                    check_text("panel.list.item.detail", d, MAX_TEXT)?;
                }
            }
            Ok(())
        }
        PanelNode::Button { id, label, action } => {
            check_id("panel.button.id", id)?;
            check_text("panel.button.label", label, MAX_TEXT)?;
            action.as_deref().map_or(Ok(()), |a| check_id("panel.button.action", a))
        }
        PanelNode::Field { id, label, value, .. } => {
            check_id("panel.field.id", id)?;
            check_text("panel.field.label", label, MAX_TEXT)?;
            value.as_deref().map_or(Ok(()), |v| check_text("panel.field.value", v, MAX_TEXT))
        }
        PanelNode::Group { title, nodes } => {
            check_text("panel.group.title", title, MAX_TEXT)?;
            nodes.iter().try_for_each(|n| node_check(n, depth + 1, count))
        }
        PanelNode::Unknown => Ok(()),
    }
}

impl Validate for Panel {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("panel.id", &self.id)?;
        check_text("panel.title", &self.title, MAX_TEXT)?;
        let mut count = 0;
        self.nodes.iter().try_for_each(|n| node_check(n, 1, &mut count))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn nested(depth: usize) -> PanelNode {
        let mut n = PanelNode::Text { text: "x".into() };
        for _ in 0..depth {
            n = PanelNode::Group { title: "g".into(), nodes: vec![n] };
        }
        n
    }

    #[test]
    fn ext_017_every_panel_node_round_trips_and_an_unknown_node_is_tolerated() {
        let p = Panel {
            id: "queue".into(),
            title: "Queue".into(),
            nodes: vec![
                PanelNode::Text { text: "Open tickets".into() },
                PanelNode::List { id: "l".into(), title: Some("Mine".into()), items: vec![PanelListItem { id: "1".into(), label: "One".into(), detail: None }] },
                PanelNode::Button { id: "b".into(), label: "Refresh".into(), action: Some("refresh".into()) },
                PanelNode::Field { id: "f".into(), label: "Note".into(), kind: FieldKind::Text, value: Some("v".into()) },
                PanelNode::Group { title: "More".into(), nodes: vec![PanelNode::Text { text: "t".into() }] },
            ],
        };
        let text = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<Panel>(&text).unwrap(), p);
        p.validate().unwrap();
        let q: Panel = serde_json::from_value(json!({"id": "x", "title": "X", "nodes": [{"node": "hologram", "a": 1}]})).unwrap();
        assert_eq!(q.nodes, vec![PanelNode::Unknown]);
    }

    #[test]
    fn ext_017_a_panel_that_is_too_deep_or_too_big_is_refused() {
        let ok = Panel { id: "p".into(), title: "P".into(), nodes: vec![nested(MAX_DEPTH - 1)] };
        ok.validate().unwrap();
        let deep = Panel { id: "p".into(), title: "P".into(), nodes: vec![nested(MAX_DEPTH + 1)] };
        assert!(deep.validate().unwrap_err().reason.contains("nested"));
        let big = Panel { id: "p".into(), title: "P".into(), nodes: (0..=MAX_ENTRIES).map(|_| PanelNode::Unknown).collect() };
        assert!(big.validate().is_err());
        let bad_id = Panel { id: String::new(), title: "P".into(), nodes: vec![] };
        assert!(bad_id.validate().is_err());
    }
}
