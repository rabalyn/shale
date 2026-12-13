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
        /// A value kept by the host in the keyring and never in a file or sent to the add-on (EXT-104, feature
        /// `account-schema`); in a manifest's account schema only.
        Secret = "secret",
        /// A list of records, each a row of fields of the other kinds (EXT-104, feature `account-schema`); in a
        /// manifest's account schema only.
        List = "list",
        /// The id of a login of the host's registry (EXT-194, feature `account-schema`); in a manifest's account schema only, at
        /// the top of the form (not in a record). The value is no secret: the host builds the account's server and credentials from
        /// the login.
        Login = "login",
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
    /// Feature `session-secret` (EXT-168, #1021): like `OpenUrlAndWait`, and the redirect's `give` (the OAuth `code` or the SSO `loginToken`) is
    /// handed to **this add-on only, once**, in the answer's values ([`RedirectAnswer`](super::RedirectAnswer)); matrix-sdk does the token
    /// exchange itself. A host that does not know the step ends the flow with `Unknown`.
    OpenUrlAndGive {
        url: String,
        give: super::RedirectGive,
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

/// The value that stands in a [`FlowAnswer`] for a password field or an OAuth `code` the host keeps in the keyring
/// (EXT-094, feature `credential-stored`): `{"stored": true}`. The add-on never gets the secret itself.
pub fn stored_marker() -> Value {
    serde_json::json!({"stored": true})
}

/// Whether a value of a [`FlowAnswer`] is the [`stored_marker`].
pub fn is_stored_marker(value: &Value) -> bool {
    value.as_object().is_some_and(|o| o.len() == 1 && o.get("stored") == Some(&Value::Bool(true)))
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

    // spec: EXT-094
    #[test]
    fn ext_094_a_stored_credential_is_answered_with_a_marker_and_no_value() {
        assert_eq!(stored_marker(), json!({"stored": true}));
        assert!(is_stored_marker(&stored_marker()));
        for other in [json!("hunter2"), json!({"stored": false}), json!({"stored": true, "value": "x"}), json!(null), json!(true)] {
            assert!(!is_stored_marker(&other), "{other}");
        }
        let a = FlowAnswer { values: Some(json!({"url": "https://z.example", "token": stored_marker()})), confirmed: false };
        let text = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<FlowAnswer>(&text).unwrap(), a);
        assert!(is_stored_marker(&a.values.as_ref().unwrap()["token"]));
    }

    // spec: EXT-104
    #[test]
    fn ext_104_the_secret_and_list_kinds_are_named_and_an_unknown_kind_is_other() {
        assert_eq!((FieldKind::Secret.as_str(), FieldKind::List.as_str()), ("secret", "list"));
        assert_eq!(serde_json::from_value::<FieldKind>(json!("secret")).unwrap(), FieldKind::Secret);
        assert_eq!(serde_json::from_value::<FieldKind>(json!("list")).unwrap(), FieldKind::List);
        assert_eq!(serde_json::from_value::<FieldKind>(json!("map")).unwrap(), FieldKind::Other("map".into()));
    }
}
