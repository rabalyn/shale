//! Actions and compose forms (EXT-013, EXT-059): the manifest declares an action with a JSON schema of its parameters;
//! the host decides for which items it is offered, draws the form from the schema, refuses a value that does not fit
//! before the extension is called, asks the person to confirm a destructive action, and keeps the undo token of an
//! undoable one. A compose form is an action whose schema is the form (the `compose` capability); the settings schema
//! of the manifest is drawn from the same [`Form`]. The UI draws [`Form`]; the checks and the words are here.
//!
//! The schema subset: an object with `properties` (each `type` `string`, `number`, `integer` or `boolean`, an optional
//! `title` and `default`, or an `enum` of strings, which is a choice) and `required`. The fields come in the order of
//! their ids. Any other type is refused with its name, so an extension cannot ask for a widget the host does not have.

use serde_json::{json, Map, Value};
use shale_source_protocol::{Action, InvokeParams, Item};
use std::collections::HashSet;

/// The action that undoes: the params carry the token the extension gave.
pub const UNDO_ACTION: &str = "undo";
/// The most fields of one form.
pub const MAX_FIELDS: usize = 100;
/// The most undo steps the host keeps.
pub const MAX_UNDO: usize = 20;
/// The longest undo token, in bytes.
pub const MAX_TOKEN: usize = 4096;

/// Whether the manifest's action may be offered for this item: its family fits (none: any) and the item has every
/// flag the action names. An action of the account form (`account`, EXT-104) is never offered for an item.
pub fn applies(action: &Action, item: &Item) -> bool {
    !action.account && action.applies_to.family.as_ref().is_none_or(|f| *f == item.family) && action.applies_to.flags.iter().all(|f| item.envelope.flags.contains(f))
}

/// The actions to offer for an item, in the manifest's order.
pub fn offered<'a>(actions: &'a [Action], item: &Item) -> Vec<&'a Action> {
    actions.iter().filter(|a| applies(a, item)).collect()
}

/// The widget a field is drawn as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldType {
    Text,
    Number,
    Integer,
    Boolean,
    /// One of these.
    Choice(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormField {
    pub id: String,
    pub label: String,
    pub kind: FieldType,
    pub required: bool,
    pub default: Option<Value>,
}

/// A form the host draws.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Form {
    pub fields: Vec<FormField>,
}

impl Form {
    /// The form of a schema (see the module); no schema is a form with no fields.
    pub fn from_schema(schema: &Value) -> Result<Form, String> {
        let Some(props) = schema.get("properties") else { return Ok(Form::default()) };
        let props = props.as_object().ok_or("the schema's properties are not an object")?;
        if props.len() > MAX_FIELDS {
            return Err(format!("the schema has more than {MAX_FIELDS} fields"));
        }
        let required: HashSet<&str> = schema.get("required").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let mut fields = Vec::new();
        for (id, p) in props {
            let ty = p.get("type").and_then(Value::as_str).unwrap_or("string");
            let kind = match p.get("enum") {
                Some(options) => {
                    let options: Option<Vec<String>> = options.as_array().map(|a| a.iter().map(|o| o.as_str().map(str::to_string)).collect()).unwrap_or(None);
                    match options {
                        Some(o) if !o.is_empty() => FieldType::Choice(o),
                        _ => return Err(format!("the field {id:?} has an enum that is not a list of texts")),
                    }
                }
                None => match ty {
                    "string" => FieldType::Text,
                    "number" => FieldType::Number,
                    "integer" => FieldType::Integer,
                    "boolean" => FieldType::Boolean,
                    other => return Err(format!("the field {id:?} has the type {other:?}, which the host cannot draw")),
                },
            };
            let label = p.get("title").and_then(Value::as_str).filter(|t| !t.trim().is_empty()).unwrap_or(id).to_string();
            fields.push(FormField { id: id.clone(), label, kind, required: required.contains(id.as_str()), default: p.get("default").cloned() });
        }
        // a JSON object has no order of its own: the fields come in the order of their ids
        fields.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(Form { fields })
    }

    /// The values checked against the fields: a required one is there (a default counts), a number is a number, a
    /// choice is one of its options; text is trimmed. What the form does not declare is dropped. The problems are in
    /// words, one per field.
    pub fn check(&self, values: &Value) -> Result<Value, Vec<String>> {
        let given = values.as_object();
        let mut out = Map::new();
        let mut problems = Vec::new();
        for f in &self.fields {
            let v = given.and_then(|o| o.get(&f.id)).filter(|v| !v.is_null()).or(f.default.as_ref());
            let Some(v) = v else {
                if f.required {
                    problems.push(format!("{} is required", f.label));
                }
                continue;
            };
            let text = v.as_str();
            let fixed = match &f.kind {
                FieldType::Text => text.map(str::trim).filter(|t| !f.required || !t.is_empty()).map(|t| json!(t)),
                FieldType::Number => v.as_f64().or_else(|| text.and_then(|t| t.trim().parse().ok())).filter(|n: &f64| n.is_finite()).map(|n| json!(n)),
                FieldType::Integer => v.as_i64().or_else(|| text.and_then(|t| t.trim().parse().ok())).map(|n| json!(n)),
                FieldType::Boolean => v.as_bool().map(|b| json!(b)),
                FieldType::Choice(options) => text.filter(|t| options.iter().any(|o| o == t)).map(|t| json!(t)),
            };
            match fixed {
                Some(value) => {
                    out.insert(f.id.clone(), value);
                }
                None => problems.push(match &f.kind {
                    FieldType::Text => format!("{} is required", f.label),
                    FieldType::Number => format!("{} must be a number", f.label),
                    FieldType::Integer => format!("{} must be a whole number", f.label),
                    FieldType::Boolean => format!("{} must be yes or no", f.label),
                    FieldType::Choice(options) => format!("{} must be one of: {}", f.label, options.join(", ")),
                }),
            }
        }
        if problems.is_empty() {
            Ok(Value::Object(out))
        } else {
            Err(problems)
        }
    }
}

/// The form of an action's parameters.
pub fn form_of(action: &Action) -> Result<Form, String> {
    match &action.params_schema {
        Some(schema) => Form::from_schema(schema).map_err(|e| format!("{}: {e}", action.id)),
        None => Ok(Form::default()),
    }
}

/// An action ready to send, except for the person's confirmation when it is destructive.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    invoke: InvokeParams,
    /// What the host asks before sending: a destructive action is confirmed by the host, never by the extension.
    pub confirm: Option<String>,
}

impl Prepared {
    /// The `invoke` params to send. A destructive action needs `confirmed`: the answer of the host's own question.
    pub fn send(self, confirmed: bool) -> Result<InvokeParams, String> {
        match (&self.confirm, confirmed) {
            (Some(_), false) => Err("this action must be confirmed first".into()),
            _ => Ok(self.invoke),
        }
    }
}

/// Checks `values` against the action's form and prepares the `invoke` for `items` of `account`.
pub fn prepare(account: &str, action: &Action, items: &[String], values: &Value) -> Result<Prepared, Vec<String>> {
    let form = form_of(action).map_err(|e| vec![e])?;
    let params = form.check(values)?;
    let confirm = action.destructive.then(|| {
        let what = match items.len() {
            0 => String::new(),
            1 => " 1 item".to_string(),
            n => format!(" {n} items"),
        };
        let undo = if action.undoable { "You can undo this." } else { "This cannot be undone." };
        format!("{}{what}? {undo}", action.label.trim().trim_end_matches('?'))
    });
    Ok(Prepared { invoke: InvokeParams { account: account.to_string(), action: action.id.clone(), items: items.to_vec(), params, record: None }, confirm })
}

/// The undo token in the result of an undoable action (`{"undo": "<token>"}`).
pub fn undo_token(result: &Value) -> Option<String> {
    result.get("undo").and_then(Value::as_str).filter(|t| !t.is_empty() && t.len() <= MAX_TOKEN).map(str::to_string)
}

struct UndoStep {
    account: String,
    label: String,
    /// the undo token the extension gave (opaque, not a credential)
    undo_token: String,
}

/// The undo steps the host keeps, the newest last; the oldest go when there are more than [`MAX_UNDO`].
#[derive(Default)]
pub struct UndoLog {
    steps: Vec<UndoStep>,
}

impl UndoLog {
    #[cfg(test)]
    pub fn new() -> UndoLog {
        UndoLog::default()
    }

    /// Keeps the token of `action`'s `result` when the action is undoable and gave one; returns whether it did.
    pub fn record(&mut self, account: &str, action: &Action, result: &Value) -> bool {
        let Some(token) = action.undoable.then(|| undo_token(result)).flatten() else { return false };
        self.steps.push(UndoStep { account: account.to_string(), label: action.label.clone(), undo_token: token });
        if self.steps.len() > MAX_UNDO {
            self.steps.remove(0);
        }
        true
    }

    /// What Undo would undo, for its menu entry.
    pub fn next_label(&self) -> Option<&str> {
        self.steps.last().map(|s| s.label.as_str())
    }

    /// Takes the newest step as the `invoke` that undoes it.
    pub fn undo(&mut self) -> Option<InvokeParams> {
        let s = self.steps.pop()?;
        Some(InvokeParams { account: s.account, action: UNDO_ACTION.into(), items: vec![], params: json!({"token": s.undo_token}), record: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shale_source_protocol::{AppliesTo, Envelope, Family};

    fn action(id: &str) -> Action {
        Action { id: id.into(), label: id.to_uppercase(), applies_to: AppliesTo::default(), params_schema: None, destructive: false, undoable: false, account: false }
    }

    fn item(family: Family, flags: &[&str]) -> Item {
        Item { id: "1".into(), collection: "c".into(), family, envelope: Envelope { flags: flags.iter().map(|f| f.to_string()).collect(), ..Envelope::default() }, body: None, attachments: vec![], payload: None }
    }

    fn schema() -> Value {
        json!({"type": "object", "required": ["subject", "n"], "properties": {
            "subject": {"type": "string", "title": "Subject"},
            "n": {"type": "integer"},
            "ratio": {"type": "number", "default": 0.5},
            "urgent": {"type": "boolean"},
            "state": {"enum": ["open", "closed"], "title": "State"}
        }})
    }

    // spec: EXT-013, EXT-059
    #[test]
    fn ext_059_an_action_is_offered_only_for_the_items_it_applies_to() {
        let any = action("any");
        let tickets = Action { applies_to: AppliesTo { family: Some(Family::Ticket), flags: vec![] }, ..action("t") };
        let unread = Action { applies_to: AppliesTo { family: None, flags: vec!["unread".into()] }, ..action("u") };
        let both = Action { applies_to: AppliesTo { family: Some(Family::Ticket), flags: vec!["unread".into(), "starred".into()] }, ..action("b") };
        let all = [any, tickets, unread, both];
        let names = |i: &Item| offered(&all, i).iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        assert_eq!(names(&item(Family::Ticket, &[])), ["any", "t"]);
        assert_eq!(names(&item(Family::Post, &["unread"])), ["any", "u"]);
        assert_eq!(names(&item(Family::Ticket, &["unread", "starred"])), ["any", "t", "u", "b"]);
        assert_eq!(names(&item(Family::Other("x".into()), &["starred"])), ["any"]);
    }

    // spec: EXT-104
    #[test]
    fn ext_104_an_action_of_the_account_form_is_never_offered_for_an_item() {
        let check = Action { account: true, ..action("check") };
        let all = [action("any"), check];
        assert_eq!(offered(&all, &item(Family::Ticket, &[])).iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["any"]);
    }

    // spec: EXT-013, EXT-059
    #[test]
    fn ext_059_the_form_comes_from_the_schema_and_a_type_the_host_cannot_draw_is_refused() {
        let f = Form::from_schema(&schema()).unwrap();
        let ids: Vec<&str> = f.fields.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["n", "ratio", "state", "subject", "urgent"], "in the order of the ids");
        let by = |id: &str| f.fields.iter().find(|f| f.id == id).unwrap();
        assert_eq!((by("subject").label.as_str(), by("subject").required, by("n").label.as_str()), ("Subject", true, "n"));
        assert_eq!(by("state").kind, FieldType::Choice(vec!["open".into(), "closed".into()]));
        assert_eq!(by("ratio").default, Some(json!(0.5)));
        assert_eq!(Form::from_schema(&json!({})).unwrap(), Form::default());
        assert_eq!(form_of(&action("x")).unwrap(), Form::default());
        for (bad, word) in
            [(json!({"properties": {"a": {"type": "array"}}}), "array"), (json!({"properties": {"a": {"enum": [1, 2]}}}), "enum"), (json!({"properties": {"a": {"enum": []}}}), "enum"), (json!({"properties": []}), "not an object")]
        {
            let e = Form::from_schema(&bad).unwrap_err();
            assert!(e.contains(word), "{e}");
        }
        let many: Map<String, Value> = (0..=MAX_FIELDS).map(|i| (format!("f{i}"), json!({"type": "string"}))).collect();
        assert!(Form::from_schema(&json!({"properties": many})).is_err());
        let with_bad = Action { params_schema: Some(json!({"properties": {"a": {"type": "object"}}})), ..action("act") };
        assert!(form_of(&with_bad).unwrap_err().starts_with("act: "));
    }

    // spec: EXT-013, EXT-059
    #[test]
    fn ext_059_a_value_that_does_not_fit_is_refused_before_the_extension_is_called() {
        let f = Form::from_schema(&schema()).unwrap();
        let ok = f.check(&json!({"subject": "  Hi ", "n": "7", "urgent": true, "state": "closed", "stray": 1})).unwrap();
        assert_eq!(ok, json!({"subject": "Hi", "n": 7, "ratio": 0.5, "urgent": true, "state": "closed"}), "trimmed, parsed, the default filled, the stray dropped");
        let problems = f.check(&json!({"subject": " ", "n": 1.5, "ratio": "wide", "urgent": "yes", "state": "pending"})).unwrap_err();
        assert_eq!(problems, ["n must be a whole number", "ratio must be a number", "State must be one of: open, closed", "Subject is required", "urgent must be yes or no"]);
        assert_eq!(f.check(&json!({})).unwrap_err(), ["n is required", "Subject is required"]);
        assert_eq!(f.check(&Value::Null).unwrap_err().len(), 2, "no values at all is an empty object");
        assert_eq!(f.check(&json!({"subject": 5, "n": 1})).unwrap_err(), ["Subject is required"]);
    }

    // spec: EXT-013, EXT-059
    #[test]
    fn ext_059_a_destructive_action_is_confirmed_by_the_host_first_and_names_whether_it_can_be_undone() {
        let delete = Action { destructive: true, label: "Delete?".into(), ..action("delete") };
        let p = prepare("a", &delete, &["1".into(), "2".into()], &json!({})).unwrap();
        assert_eq!(p.confirm.as_deref(), Some("Delete 2 items? This cannot be undone."));
        assert_eq!(p.clone().send(false).unwrap_err(), "this action must be confirmed first");
        let sent = p.send(true).unwrap();
        assert_eq!((sent.account.as_str(), sent.action.as_str(), sent.items.len()), ("a", "delete", 2));
        let archive = Action { destructive: true, undoable: true, label: "Archive".into(), ..action("archive") };
        assert_eq!(prepare("a", &archive, &["1".into()], &json!({})).unwrap().confirm.as_deref(), Some("Archive 1 item? You can undo this."));
        assert_eq!(prepare("a", &archive, &[], &json!({})).unwrap().confirm.as_deref(), Some("Archive? You can undo this."));
        // a plain action needs no confirmation, and its form is checked
        let plain = Action { params_schema: Some(schema()), ..action("edit") };
        assert!(prepare("a", &plain, &[], &json!({})).is_err());
        let ready = prepare("a", &plain, &["1".into()], &json!({"subject": "s", "n": 1})).unwrap();
        assert!(ready.confirm.is_none());
        assert_eq!(ready.send(false).unwrap().params["subject"], json!("s"), "no confirmation is needed");
        let broken = Action { params_schema: Some(json!({"properties": {"a": {"type": "array"}}})), ..action("broken") };
        assert_eq!(prepare("a", &broken, &[], &json!({})).unwrap_err().len(), 1);
    }

    // spec: EXT-013, EXT-059
    #[test]
    fn ext_059_the_undo_token_of_an_undoable_action_is_kept_and_undoes_the_newest_first() {
        let undoable = Action { undoable: true, label: "Archive".into(), ..action("archive") };
        let plain = action("tag");
        let mut log = UndoLog::new();
        assert!(log.undo().is_none() && log.next_label().is_none());
        assert!(!log.record("a", &plain, &json!({"undo": "t0"})), "an action that is not undoable keeps nothing");
        assert!(!log.record("a", &undoable, &json!({"done": true})), "no token, nothing to keep");
        assert!(!log.record("a", &undoable, &json!({"undo": ""})) && !log.record("a", &undoable, &json!({"undo": "x".repeat(MAX_TOKEN + 1)})));
        assert!(log.record("a", &undoable, &json!({"undo": "t1"})) && log.record("b", &undoable, &json!({"undo": "t2"})));
        assert_eq!(log.next_label(), Some("Archive"));
        let u = log.undo().unwrap();
        assert_eq!((u.account.as_str(), u.action.as_str()), ("b", "undo"));
        assert_eq!(u.params, json!({"token": "t2"}));
        assert_eq!(log.undo().unwrap().params, json!({"token": "t1"}));
        assert!(log.undo().is_none());
        for i in 0..MAX_UNDO + 3 {
            log.record("a", &undoable, &json!({"undo": format!("t{i}")}));
        }
        let mut tokens = Vec::new();
        while let Some(u) = log.undo() {
            tokens.push(u.params["token"].as_str().unwrap().to_string());
        }
        assert_eq!(tokens.len(), MAX_UNDO);
        assert_eq!(tokens[0], format!("t{}", MAX_UNDO + 2), "the newest first, the oldest dropped");
    }
}
