//! The sign-in step machine (EXT-012, EXT-056): the extension names a step, the host draws it, collects the answer and
//! sends it back with `invoke` of the action `sign_in`; the extension's result is the next step. The host runs the
//! loopback listener of an `open_url_and_wait` step (the generic one of `oauth_loopback.rs`, EXT-040), so the
//! extension never opens a port or a browser. The password fields of a step are typed into the host and are never
//! logged ([`SignIn::loggable`]); drawing the steps is the UI's, from [`View`].

use crate::oauth_loopback::{parse_callback, Loopback, LoopbackError};
use serde_json::{json, Map, Value};
use shale_source_protocol::{FieldKind, FlowAnswer, FlowField, FlowStep, InvokeParams};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// The action of the `invoke` that carries an answer.
pub const ACTION: &str = "sign_in";

/// What the UI draws for a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    /// A form: one widget per field (a password field masked).
    Form(Vec<FlowField>),
    /// "Continue in your browser": the host has opened `url` (the placeholders replaced) and waits.
    Browser {
        url: String,
    },
    /// A code to type somewhere else.
    Code {
        code: String,
        hint: Option<String>,
    },
    /// A QR code of `data`.
    Qr(String),
    /// Emoji to compare with another device; the person confirms or says they differ.
    Emoji(Vec<String>),
    Done,
    Failed(String),
}

struct Listener {
    loopback: Loopback,
    redirect_uri: String,
    state: String,
}

/// One sign-in of one account.
pub struct SignIn {
    account: String,
    step: FlowStep,
    listener: Option<Listener>,
}

/// Everything except letters, digits and `-._~` is percent-encoded.
fn percent(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Binds the listener of a browser step; the URL must be a web address (a `file:` or `javascript:` address is never
/// opened for an extension).
fn listen(step: &FlowStep) -> Result<Option<Listener>, String> {
    let FlowStep::OpenUrlAndWait { url } = step else { return Ok(None) };
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("the add-on asked to open an address that is not a web address".into());
    }
    let loopback = Loopback::bind().map_err(|e| e.to_string())?;
    let redirect_uri = format!("http://127.0.0.1:{}/", loopback.port);
    Ok(Some(Listener { loopback, redirect_uri, state: crate::random::random_hex(16) }))
}

impl SignIn {
    /// Starts at `first` (the `login` step of an account that needs one, or the first result of the sign-in action).
    pub fn start(account: &str, first: FlowStep) -> Result<SignIn, String> {
        let listener = listen(&first)?;
        Ok(SignIn { account: account.to_string(), step: first, listener })
    }

    pub fn step(&self) -> &FlowStep {
        &self.step
    }

    /// Nothing more to ask: the flow is done, failed, or at a step this Shale does not know.
    pub fn finished(&self) -> bool {
        matches!(self.step, FlowStep::Done | FlowStep::Failed { .. } | FlowStep::Unknown)
    }

    /// What to draw now.
    pub fn view(&self) -> View {
        match &self.step {
            FlowStep::Input { fields } => View::Form(fields.clone()),
            FlowStep::OpenUrlAndWait { url } => {
                let l = self.listener.as_ref().expect("a browser step has a listener");
                View::Browser { url: url.replace("{redirect_uri}", &percent(&l.redirect_uri)).replace("{state}", &percent(&l.state)) }
            }
            FlowStep::ShowCode { code, hint } => View::Code { code: code.clone(), hint: hint.clone() },
            FlowStep::ShowQr { data } => View::Qr(data.clone()),
            FlowStep::ConfirmEmoji { emoji } => View::Emoji(emoji.clone()),
            FlowStep::Done => View::Done,
            FlowStep::Failed { reason } => View::Failed(reason.clone()),
            FlowStep::Unknown => View::Failed("The add-on asked for a sign-in step this version of Shale does not know. Update Shale.".into()),
        }
    }

    /// The answer to an `input` step: every declared field checked (a required one is there, a number is a number, a
    /// required checkbox is ticked) and nothing else passes. The problems are in words for the form, one per field.
    pub fn answer_input(&self, values: &Value) -> Result<FlowAnswer, Vec<String>> {
        let FlowStep::Input { fields } = &self.step else { return Err(vec!["this step takes no input".into()]) };
        let mut out = Map::new();
        let mut problems = Vec::new();
        for f in fields {
            let given = values.get(&f.id).filter(|v| !v.is_null());
            let text = given.and_then(Value::as_str);
            match (&f.kind, given) {
                (FieldKind::Checkbox, v) => {
                    let on = v.and_then(Value::as_bool).unwrap_or(false);
                    if f.required && !on {
                        problems.push(format!("{} must be ticked", f.label));
                    }
                    out.insert(f.id.clone(), json!(on));
                }
                (_, None) => {
                    if f.required {
                        problems.push(format!("{} is required", f.label));
                    }
                }
                (FieldKind::Number, Some(v)) => match v.as_f64().or_else(|| text.and_then(|t| t.trim().parse::<f64>().ok())) {
                    Some(n) if n.is_finite() => {
                        out.insert(f.id.clone(), json!(n));
                    }
                    _ => problems.push(format!("{} must be a number", f.label)),
                },
                (_, Some(v)) => match text {
                    // a password is passed as typed, any other text without the spaces around it
                    Some(t) if f.kind == FieldKind::Password => {
                        if f.required && t.is_empty() {
                            problems.push(format!("{} is required", f.label));
                        }
                        out.insert(f.id.clone(), json!(t));
                    }
                    Some(t) => {
                        if f.required && t.trim().is_empty() {
                            problems.push(format!("{} is required", f.label));
                        }
                        out.insert(f.id.clone(), json!(t.trim()));
                    }
                    None => problems.push(format!("{} must be text (not {v})", f.label)),
                },
            }
        }
        if problems.is_empty() {
            Ok(FlowAnswer { values: Some(Value::Object(out)), confirmed: true })
        } else {
            Err(problems)
        }
    }

    /// The answer to a code, a QR code or an emoji step: the person confirmed or cancelled.
    pub fn answer_confirm(&self, confirmed: bool) -> FlowAnswer {
        FlowAnswer { values: None, confirmed }
    }

    /// Waits for the browser's redirect on the loopback listener (a worker thread does this, not the UI): the answer
    /// carries the `code` and the `redirect_uri` the extension needs. The state in the redirect must be the one the
    /// host made; anything else is answered with an error page and ignored (EXT-040).
    pub fn wait_redirect(&self, cancel: &AtomicBool, timeout: Duration) -> Result<FlowAnswer, LoopbackError> {
        let Some(l) = self.listener.as_ref() else { return Err(LoopbackError::Local("this step does not wait for a browser".into())) };
        let (port, state) = (l.loopback.port, l.state.as_str());
        let code = l.loopback.wait(cancel, timeout, &|head| parse_callback(head, port, state))?;
        Ok(FlowAnswer { values: Some(json!({"code": code, "redirect_uri": l.redirect_uri})), confirmed: true })
    }

    /// The `invoke` params that carry `answer` to the extension (EXT-056).
    pub fn request(&self, answer: &FlowAnswer) -> InvokeParams {
        InvokeParams { account: self.account.clone(), action: ACTION.into(), items: vec![], params: serde_json::to_value(answer).unwrap_or(Value::Null), record: None }
    }

    /// The same answer for a log: the password fields of the current step are `***`.
    pub fn loggable(&self, answer: &FlowAnswer) -> Value {
        let mut v = serde_json::to_value(answer).unwrap_or(Value::Null);
        if let (FlowStep::Input { fields }, Some(values)) = (&self.step, v.get_mut("values").and_then(Value::as_object_mut)) {
            for f in fields.iter().filter(|f| f.kind == FieldKind::Password) {
                if values.contains_key(&f.id) {
                    values.insert(f.id.clone(), json!("***"));
                }
            }
        }
        v
    }

    /// The extension's result of `sign_in` is the next step. A result that is not a step ends the flow as failed.
    pub fn advance(&mut self, result: &Value) -> Result<(), String> {
        let next: FlowStep = serde_json::from_value(result.clone()).map_err(|e| format!("the add-on's answer is not a sign-in step: {e}"))?;
        self.listener = listen(&next)?;
        self.step = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::services::testkit::{host_answering, invoke_with};
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::atomic::Ordering;

    fn field(id: &str, kind: FieldKind, required: bool) -> FlowField {
        FlowField { id: id.into(), label: id.to_uppercase(), kind, required }
    }

    fn form() -> SignIn {
        let fields =
            vec![field("user", FieldKind::Text, true), field("password", FieldKind::Password, true), field("port", FieldKind::Number, false), field("agree", FieldKind::Checkbox, true), field("note", FieldKind::Other("x".into()), false)];
        SignIn::start("acct", FlowStep::Input { fields }).unwrap()
    }

    fn get(port: u16, target: &str) -> u16 {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(s, "GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").unwrap();
        let mut raw = String::new();
        let _ = s.read_to_string(&mut raw);
        raw.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0)
    }

    // spec: EXT-056, EXT-012
    #[test]
    fn ext_056_an_input_step_checks_every_field_before_the_answer_is_sent() {
        let s = form();
        assert!(matches!(s.view(), View::Form(f) if f.len() == 5));
        let ok = s.answer_input(&json!({"user": "  ann ", "password": " pw ", "port": "993", "agree": true, "note": "n", "stray": 1})).unwrap();
        assert_eq!(ok.values.unwrap(), json!({"user": "ann", "password": " pw ", "port": 993.0, "agree": true, "note": "n"}), "text is trimmed, a password is not, a stray value is dropped");
        let problems = s.answer_input(&json!({"user": " ", "port": "many", "agree": false})).unwrap_err();
        assert_eq!(problems, ["USER is required", "PASSWORD is required", "PORT must be a number", "AGREE must be ticked"]);
        assert_eq!(s.answer_input(&json!({"user": 5, "password": "x", "agree": true})).unwrap_err().len(), 1);
        assert_eq!(s.answer_input(&json!({"user": "u", "password": "", "agree": true})).unwrap_err(), ["PASSWORD is required"], "an empty password is none");
        // the optional fields may be left out; an unticked optional checkbox is false
        let optional = SignIn::start("a", FlowStep::Input { fields: vec![field("c", FieldKind::Checkbox, false), field("t", FieldKind::Text, false)] }).unwrap();
        assert_eq!(optional.answer_input(&json!({})).unwrap().values.unwrap(), json!({"c": false}));
        // a step that takes no input refuses an input answer
        assert!(SignIn::start("a", FlowStep::Done).unwrap().answer_input(&json!({})).is_err());
    }

    // spec: EXT-056
    #[test]
    fn ext_056_a_password_is_never_in_what_is_logged() {
        let s = form();
        let answer = s.answer_input(&json!({"user": "ann", "password": "hunter2", "agree": true})).unwrap();
        let logged = s.loggable(&answer).to_string();
        assert!(!logged.contains("hunter2") && logged.contains("***") && logged.contains("ann"), "{logged}");
        assert_eq!(s.request(&answer).action, "sign_in");
        assert_eq!(s.request(&answer).params["values"]["user"], json!("ann"));
        assert_eq!(s.loggable(&FlowAnswer::default()), json!({"confirmed": false}));
    }

    // spec: EXT-056, EXT-012
    #[test]
    fn ext_056_every_step_has_a_view_and_an_unknown_step_ends_the_flow() {
        let at = |step| SignIn::start("a", step).unwrap();
        assert_eq!(at(FlowStep::ShowCode { code: "AB".into(), hint: Some("h".into()) }).view(), View::Code { code: "AB".into(), hint: Some("h".into()) });
        assert_eq!(at(FlowStep::ShowQr { data: "q".into() }).view(), View::Qr("q".into()));
        assert_eq!(at(FlowStep::ConfirmEmoji { emoji: vec!["a".into()] }).view(), View::Emoji(vec!["a".into()]));
        assert_eq!(at(FlowStep::Done).view(), View::Done);
        assert_eq!(at(FlowStep::Failed { reason: "no".into() }).view(), View::Failed("no".into()));
        let unknown = at(FlowStep::Unknown);
        assert!(unknown.finished() && matches!(unknown.view(), View::Failed(t) if t.contains("Update Shale")));
        assert!(!form().finished() && at(FlowStep::Done).finished());
        assert!(at(FlowStep::ShowQr { data: "q".into() }).answer_confirm(true).confirmed);
        assert!(!at(FlowStep::ShowQr { data: "q".into() }).answer_confirm(false).confirmed);
    }

    // spec: EXT-056
    #[test]
    fn ext_056_the_browser_step_is_a_web_address_with_the_placeholders_filled_and_the_host_listens() {
        assert!(SignIn::start("a", FlowStep::OpenUrlAndWait { url: "file:///etc/passwd".into() }).is_err());
        assert!(SignIn::start("a", FlowStep::OpenUrlAndWait { url: "javascript:alert(1)".into() }).is_err());
        let s = SignIn::start("a", FlowStep::OpenUrlAndWait { url: "https://idp.example/auth?redirect_uri={redirect_uri}&state={state}".into() }).unwrap();
        let View::Browser { url } = s.view() else { panic!("a browser view") };
        let l = s.listener.as_ref().unwrap();
        assert!(url.contains(&format!("redirect_uri=http%3A%2F%2F127.0.0.1%3A{}%2F", l.loopback.port)), "{url}");
        assert!(url.contains(&format!("state={}", l.state)) && !url.contains('{'), "{url}");
        assert_eq!(l.state.len(), 32);
        // a flow that is not at a browser step has no listener to wait on
        assert!(form().wait_redirect(&AtomicBool::new(false), Duration::from_millis(10)).is_err());
    }

    // spec: EXT-056
    #[test]
    fn ext_056_the_redirect_with_the_hosts_state_gives_the_code_and_a_wrong_state_is_ignored() {
        let s = SignIn::start("a", FlowStep::OpenUrlAndWait { url: "https://idp.example/auth?s={state}".into() }).unwrap();
        let l = s.listener.as_ref().unwrap();
        let (port, state) = (l.loopback.port, l.state.clone());
        let t = std::thread::spawn(move || (get(port, "/?code=evil&state=wrong"), get(port, &format!("/?code=good%2F1&state={state}"))));
        let answer = s.wait_redirect(&AtomicBool::new(false), Duration::from_secs(10)).unwrap();
        assert_eq!(t.join().unwrap(), (400, 200));
        assert_eq!(answer.values.unwrap(), json!({"code": "good/1", "redirect_uri": format!("http://127.0.0.1:{port}/")}));
        assert!(answer.confirmed);
        // cancelling and a timeout end the wait
        let cancel = AtomicBool::new(true);
        assert_eq!(s.wait_redirect(&cancel, Duration::from_secs(10)).unwrap_err(), LoopbackError::Cancelled);
        cancel.store(false, Ordering::SeqCst);
        assert_eq!(s.wait_redirect(&cancel, Duration::from_millis(60)).unwrap_err(), LoopbackError::TimedOut);
    }

    // spec: EXT-056
    #[test]
    fn ext_056_a_whole_sign_in_runs_step_by_step_through_the_host() {
        // the extension answers `invoke` with its next step: here, always a code to confirm
        let next = json!({"step": "show_code", "code": "WXYZ"});
        let (host, _rx) = host_answering("zammad", None, vec![], next);
        let mut s = form();
        let answer = s.answer_input(&json!({"user": "ann", "password": "pw", "agree": true})).unwrap();
        let params = serde_json::to_value(s.request(&answer)).unwrap();
        let result = invoke_with(&host, params);
        s.advance(&result).unwrap();
        assert_eq!(s.view(), View::Code { code: "WXYZ".into(), hint: None });
        // then done
        s.advance(&json!({"step": "done"})).unwrap();
        assert!(s.finished() && s.view() == View::Done && s.step() == &FlowStep::Done);
        // a step that is not a step, and a browser step that is not a web address, are refused
        assert!(s.advance(&json!("done")).is_err());
        assert!(s.advance(&json!({"step": "open_url_and_wait", "url": "ftp://x"})).is_err());
        assert!(s.finished(), "a refused step leaves the flow where it was");
    }
}
