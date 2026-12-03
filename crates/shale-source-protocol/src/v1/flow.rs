//! The sign-in step machine (EXT-012): the extension names a step, the host draws it and answers.

use serde::{Deserialize, Serialize};
use serde_json::Value;

open_enum! {
    FieldKind {
        Text = "text",
        /// Collected by the host and typed in by the person; never logged.
        Password = "password",
        Number = "number",
        Checkbox = "checkbox",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlowField {
    pub id: String,
    pub label: String,
    pub kind: FieldKind,
    #[serde(default)]
    pub required: bool,
}

/// One step of a flow: `{"step": "input", ...}`. A step this version does not know is `Unknown`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum FlowStep {
    Input {
        fields: Vec<FlowField>,
    },
    /// The host opens `url` and runs the loopback listener that waits for the redirect.
    OpenUrlAndWait {
        url: String,
    },
    ShowCode {
        code: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hint: Option<String>,
    },
    /// `data` is the text the host draws as a QR code.
    ShowQr {
        data: String,
    },
    ConfirmEmoji {
        emoji: Vec<String>,
    },
    Done,
    Failed {
        reason: String,
    },
    #[serde(other)]
    Unknown,
}

/// What the host answers to a step: the values of an `input`, or the outcome of the others.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlowAnswer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Value>,
    /// The person confirmed (the emoji match, the code was entered) or cancelled.
    #[serde(default)]
    pub confirmed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ext_012_every_flow_step_round_trips() {
        for s in [
            FlowStep::Input { fields: vec![FlowField { id: "u".into(), label: "User".into(), kind: FieldKind::Text, required: true }] },
            FlowStep::OpenUrlAndWait { url: "https://example.org/auth".into() },
            FlowStep::ShowCode { code: "ABCD".into(), hint: Some("on your phone".into()) },
            FlowStep::ShowQr { data: "otpauth://x".into() },
            FlowStep::ConfirmEmoji { emoji: vec!["a".into(), "b".into()] },
            FlowStep::Done,
            FlowStep::Failed { reason: "denied".into() },
        ] {
            let text = serde_json::to_string(&s).unwrap();
            assert_eq!(serde_json::from_str::<FlowStep>(&text).unwrap(), s, "{text}");
        }
        assert_eq!(serde_json::to_value(FlowStep::Done).unwrap(), json!({"step": "done"}));
        assert_eq!(serde_json::to_value(FlowStep::ShowQr { data: "x".into() }).unwrap(), json!({"step": "show_qr", "data": "x"}));
    }

    #[test]
    fn ext_012_an_unknown_step_and_an_unknown_field_kind_are_tolerated() {
        assert_eq!(serde_json::from_value::<FlowStep>(json!({"step": "hologram", "x": 1})).unwrap(), FlowStep::Unknown);
        let s: FlowStep = serde_json::from_value(json!({"step": "input", "fields": [{"id": "a", "label": "A", "kind": "telepathy", "more": 1}], "extra": 2})).unwrap();
        let FlowStep::Input { fields } = s else { unreachable!("an input step") };
        assert_eq!(fields[0].kind, FieldKind::Other("telepathy".into()));
        assert!(!fields[0].required);
    }

    #[test]
    fn ext_012_an_answer_round_trips() {
        let a = FlowAnswer { values: Some(json!({"u": "ann"})), confirmed: true };
        assert_eq!(serde_json::from_str::<FlowAnswer>(&serde_json::to_string(&a).unwrap()).unwrap(), a);
        assert_eq!(serde_json::from_str::<FlowAnswer>("{}").unwrap(), FlowAnswer::default());
    }
}
