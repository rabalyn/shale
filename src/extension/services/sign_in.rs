//! The sign-in step machine (EXT-012, EXT-056): the extension names a step, the host draws it, collects the answer and
//! sends it back with `invoke` of the action `sign_in`; the extension's result is the next step. The host runs the
//! loopback listener of an `open_url_and_wait` step (the generic one of `oauth_loopback.rs`, EXT-040), so the
//! extension never opens a port or a browser. The password fields of a step are typed into the host and are never
//! logged ([`SignIn::loggable`]); drawing the steps is the UI's, from [`View`].
//!
//! **A secret never reaches the add-on** (EXT-094, EXT-018, EXT-019): the value of a password field and the OAuth `code` come
//! out of an answer as [`Answer::secrets`], which the host keeps in the keyring ([`SignIn::keep`], under
//! `shale-addon/<id>/<account>/<field>`), and the answer that is sent holds `{"stored": true}` in their place. An add-on that did not
//! negotiate `credential-stored` is not sent a secret in any form: the field is refused.

use crate::extension::accounts::credential;
use crate::oauth_loopback::{parse_callback, parse_request, same_bytes, Callback, Loopback, LoopbackError};
use crate::secret::Secret;
use serde_json::{json, Map, Value};
use shale_source_protocol::{stored_marker, ChatSecret, FieldKind, FlowAnswer, FlowField, FlowStep, InvokeParams, RedirectAnswer, RedirectGive};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// The action of the `invoke` that carries an answer.
pub const ACTION: &str = "sign_in";

/// Why a secret is not taken from an add-on that did not negotiate `credential-stored` (EXT-094).
/// Why an `open_url_and_give` step is refused from an add-on that did not negotiate `session-secret` (EXT-168).
const NO_SESSION_SECRET: &str = "this add-on did not ask Shale to hand it a sign-in code (it does not offer session-secret)";

const NOT_STORED: &str = "this add-on cannot have its secrets kept by Shale (it does not offer credential-stored), and Shale never hands a password or a code to an add-on";

/// The `invoke` that asks the add-on for the first step of the sign-in of `account` (an answer with nothing in it).
pub fn start_request(account: &str) -> InvokeParams {
    InvokeParams { account: account.to_string(), action: ACTION.into(), items: vec![], params: serde_json::to_value(FlowAnswer::default()).unwrap_or(Value::Null), record: None }
}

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

/// What an answer of the person comes to: the answer for the add-on, without a secret, and the secrets the host keeps.
#[derive(Debug)]
pub struct Answer {
    pub send: FlowAnswer,
    /// The secrets by the id of the field they were typed in (`code` for the code of a browser step).
    pub secrets: Vec<(String, Secret)>,
}

/// One sign-in of one account.
pub struct SignIn {
    addon: String,
    /// The add-on negotiated `credential-stored`: it understands that a secret is stored.
    stored: bool,
    account: String,
    step: FlowStep,
    listener: Option<Listener>,
    /// The add-on negotiated `session-secret` (EXT-168): it may be handed the code of a redirect, once.
    session_secret: bool,
    /// A listener bound before the first step, for the first browser step.
    spare: Option<Listener>,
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
fn listen(step: &FlowStep, stored: bool, session_secret: bool, spare: &mut Option<Listener>) -> Result<Option<Listener>, String> {
    let url = match step {
        FlowStep::OpenUrlAndWait { url } => {
            if !stored {
                return Err(NOT_STORED.into());
            }
            url
        }
        // the code is handed to the add-on itself (EXT-168), so nothing is kept in the keyring; only an add-on that negotiated `session-secret` may ask
        FlowStep::OpenUrlAndGive { url, .. } => {
            if !session_secret {
                return Err(NO_SESSION_SECRET.into());
            }
            url
        }
        _ => return Ok(None),
    };
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("the add-on asked to open an address that is not a web address".into());
    }
    // the listener that was bound before the first step is the one of the first browser step (its address is in the add-on's first request)
    match spare.take() {
        Some(l) => Ok(Some(l)),
        None => bind_listener().map(Some),
    }
}

fn bind_listener() -> Result<Listener, String> {
    let loopback = Loopback::bind().map_err(|e| e.to_string())?;
    let redirect_uri = format!("http://127.0.0.1:{}/", loopback.port);
    Ok(Listener { loopback, redirect_uri, state: crate::random::random_hex(16) })
}

/// A loopback listener bound **before** the add-on is asked for its first step (EXT-168): an add-on whose client needs the redirect address to build the address of
/// the sign-in (matrix-sdk) is told it in its first request ([`Reserved::redirect_uri`]), and the first browser step is waited for on this very listener.
/// Built for tests only until the window starts the sign-in of a chat add-on (EXT-176, L4).
#[cfg(test)]
pub struct Reserved(Listener);

#[cfg(test)]
impl Reserved {
    pub fn bind() -> Result<Reserved, String> {
        bind_listener().map(Reserved)
    }

    /// The address the identity provider sends the person back to.
    pub fn redirect_uri(&self) -> &str {
        &self.0.redirect_uri
    }
}

/// The judgement of the redirect of a single sign-in (EXT-168): a `loginToken`, and the `state` when the add-on's address carried the host's.
fn judge_login_token(head: &str, port: u16, state: &str) -> Callback {
    let q = match parse_request(head, port) {
        Ok((_, q)) => q,
        Err(rejected) => return rejected,
    };
    if q.iter().any(|(k, v)| k == "state" && !same_bytes(v, state)) {
        return Callback::Reject(400, "the state does not match");
    }
    match q.iter().find(|(k, v)| k == "loginToken" && !v.is_empty()) {
        Some((_, t)) => Callback::Code(t.clone()),
        None => Callback::Reject(400, "no loginToken in the answer"),
    }
}

impl SignIn {
    /// Starts at `first` (the `login` step of an account that needs one, or the first result of the sign-in action), for an add-on that is not handed a
    /// session. Built for tests only: the dialog tells whether the add-on negotiated `session-secret` ([`SignIn::start_with`], EXT-168).
    #[cfg(test)]
    pub fn start(addon: &str, account: &str, first: FlowStep, stored: bool) -> Result<SignIn, String> {
        SignIn::start_with(addon, account, first, stored, false)
    }

    /// Like [`SignIn::start`], and says whether the add-on negotiated `session-secret`, which an `open_url_and_give` step needs (EXT-168).
    pub fn start_with(addon: &str, account: &str, first: FlowStep, stored: bool, session_secret: bool) -> Result<SignIn, String> {
        let listener = listen(&first, stored, session_secret, &mut None)?;
        Ok(SignIn { addon: addon.to_string(), stored, account: account.to_string(), step: first, listener, session_secret, spare: None })
    }

    /// Built for tests only until the window starts the sign-in of a chat add-on (EXT-176, L4).
    #[cfg(test)]
    /// Like [`SignIn::start_with`] for a flow whose redirect address was told to the add-on first (EXT-168): the first browser step uses `reserved`.
    pub fn start_reserved(addon: &str, account: &str, first: FlowStep, stored: bool, session_secret: bool, reserved: Reserved) -> Result<SignIn, String> {
        let mut spare = Some(reserved.0);
        let listener = listen(&first, stored, session_secret, &mut spare)?;
        Ok(SignIn { addon: addon.to_string(), stored, account: account.to_string(), step: first, listener, session_secret, spare })
    }

    #[cfg(test)]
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
            FlowStep::OpenUrlAndWait { url } | FlowStep::OpenUrlAndGive { url, .. } => {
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
    pub fn answer_input(&self, values: &Value) -> Result<Answer, Vec<String>> {
        let FlowStep::Input { fields } = &self.step else { return Err(vec!["this step takes no input".into()]) };
        let mut out = Map::new();
        let mut secrets = Vec::new();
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
                    // a password is kept as typed and never sent (EXT-094); any other text goes without the spaces around it
                    Some(t) if f.kind == FieldKind::Password => {
                        if !self.stored {
                            problems.push(format!("{}: {NOT_STORED}", f.label));
                        } else if f.required && t.is_empty() {
                            problems.push(format!("{} is required", f.label));
                        } else if !t.is_empty() {
                            secrets.push((f.id.clone(), Secret::new(t)));
                            out.insert(f.id.clone(), stored_marker());
                        }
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
            Ok(Answer { send: FlowAnswer { values: Some(Value::Object(out)), confirmed: true }, secrets })
        } else {
            Err(problems)
        }
    }

    /// The answer to a code, a QR code or an emoji step: the person confirmed or cancelled.
    pub fn answer_confirm(&self, confirmed: bool) -> FlowAnswer {
        FlowAnswer { values: None, confirmed }
    }

    /// Waits for the browser's redirect on the loopback listener (a worker thread does this, not the UI): the answer
    /// keeps the `code` (a secret, EXT-094) and tells the extension that it is stored, with the `redirect_uri` it needs. The
    /// state in the redirect must be the one the host made; anything else is answered with an error page and ignored (EXT-040).
    pub fn wait_redirect(&self, cancel: &AtomicBool, timeout: Duration) -> Result<Answer, LoopbackError> {
        let Some(l) = self.listener.as_ref() else { return Err(LoopbackError::Local("this step does not wait for a browser".into())) };
        let (port, state) = (l.loopback.port, l.state.as_str());
        if let FlowStep::OpenUrlAndGive { give, .. } = &self.step {
            return self.wait_give(l, give, cancel, timeout);
        }
        let code = l.loopback.wait(cancel, timeout, &|head| parse_callback(head, port, state))?;
        Ok(Answer { send: FlowAnswer { values: Some(json!({"code": stored_marker(), "redirect_uri": l.redirect_uri})), confirmed: true }, secrets: vec![("code".to_string(), Secret::new(&code))] })
    }

    /// The wait of a step that hands the redirect to the add-on (EXT-168): the answer holds the `code` (with the host's `state`) or the `login_token` in
    /// plain values, once, and nothing is kept in the keyring. The answer is never logged: [`SignIn::loggable`] hides its values.
    fn wait_give(&self, l: &Listener, give: &RedirectGive, cancel: &AtomicBool, timeout: Duration) -> Result<Answer, LoopbackError> {
        let (port, state) = (l.loopback.port, l.state.as_str());
        let given = match give {
            RedirectGive::Code => l.loopback.wait(cancel, timeout, &|head| parse_callback(head, port, state))?,
            RedirectGive::LoginToken => l.loopback.wait(cancel, timeout, &|head| judge_login_token(head, port, state))?,
            RedirectGive::Other(_) => return Err(LoopbackError::Local("this version of Shale does not know what the add-on asked the redirect to give".into())),
        };
        let secret = Some(ChatSecret::new(&given));
        let redirect = match give {
            RedirectGive::Code => RedirectAnswer { code: secret, state: Some(l.state.clone()), login_token: None, redirect_uri: Some(l.redirect_uri.clone()) },
            _ => RedirectAnswer { code: None, state: None, login_token: secret, redirect_uri: Some(l.redirect_uri.clone()) },
        };
        Ok(Answer { send: redirect.to_answer(), secrets: Vec::new() })
    }

    /// Keeps the secrets of an answer in the keyring (`shale-addon/<id>/<account>/<field>`), or says why they were not kept;
    /// blocking, so a worker thread does it before the answer is sent (EXT-094).
    pub fn keep(&self, secrets: &[(String, Secret)]) -> Result<(), String> {
        secrets.iter().try_for_each(|(field, value)| credential::store(&self.addon, &self.account, field, value.expose()))
    }

    /// The `invoke` params that carry `answer` to the extension (EXT-056).
    pub fn request(&self, answer: &FlowAnswer) -> InvokeParams {
        InvokeParams { account: self.account.clone(), action: ACTION.into(), items: vec![], params: serde_json::to_value(answer).unwrap_or(Value::Null), record: None }
    }

    /// The same answer for a log: the password fields of the current step are `***`.
    pub fn loggable(&self, answer: &FlowAnswer) -> Value {
        let mut v = serde_json::to_value(answer).unwrap_or(Value::Null);
        if matches!(self.step, FlowStep::OpenUrlAndGive { .. }) {
            if let Some(values) = v.get_mut("values").and_then(Value::as_object_mut) {
                for key in ["code", "login_token"] {
                    if values.contains_key(key) {
                        values.insert(key.to_string(), json!("***"));
                    }
                }
            }
        }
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
        self.listener = listen(&next, self.stored, self.session_secret, &mut self.spare)?;
        self.step = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::accounts::testkit::{self, Script};
    use crate::extension::services::testkit::{host_answering, invoke_with};
    use shale_source_protocol::{feature, methods};
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::atomic::Ordering;

    fn field(id: &str, kind: FieldKind, required: bool) -> FlowField {
        FlowField { id: id.into(), label: id.to_uppercase(), kind, required }
    }

    fn form() -> SignIn {
        let fields =
            vec![field("user", FieldKind::Text, true), field("password", FieldKind::Password, true), field("port", FieldKind::Number, false), field("agree", FieldKind::Checkbox, true), field("note", FieldKind::Other("x".into()), false)];
        SignIn::start("zammad", "acct", FlowStep::Input { fields }, true).unwrap()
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
        assert_eq!(ok.send.values.unwrap(), json!({"user": "ann", "password": {"stored": true}, "port": 993.0, "agree": true, "note": "n"}), "text is trimmed, a password is kept and never sent, a stray value is dropped");
        assert_eq!(ok.secrets.iter().map(|(f, v)| (f.as_str(), v.expose())).collect::<Vec<_>>(), [("password", " pw ")], "a password is kept as typed");
        let problems = s.answer_input(&json!({"user": " ", "port": "many", "agree": false})).unwrap_err();
        assert_eq!(problems, ["USER is required", "PASSWORD is required", "PORT must be a number", "AGREE must be ticked"]);
        assert_eq!(s.answer_input(&json!({"user": 5, "password": "x", "agree": true})).unwrap_err().len(), 1);
        assert_eq!(s.answer_input(&json!({"user": "u", "password": "", "agree": true})).unwrap_err(), ["PASSWORD is required"], "an empty password is none");
        // the optional fields may be left out; an unticked optional checkbox is false
        let optional = SignIn::start("zammad", "a", FlowStep::Input { fields: vec![field("c", FieldKind::Checkbox, false), field("t", FieldKind::Text, false)] }, true).unwrap();
        assert_eq!(optional.answer_input(&json!({})).unwrap().send.values.unwrap(), json!({"c": false}));
        // a step that takes no input refuses an input answer
        assert!(SignIn::start("zammad", "a", FlowStep::Done, true).unwrap().answer_input(&json!({})).is_err());
    }

    // spec: EXT-056
    #[test]
    fn ext_056_a_password_is_never_in_what_is_logged() {
        let s = form();
        let answer = s.answer_input(&json!({"user": "ann", "password": "hunter2", "agree": true})).unwrap();
        let logged = s.loggable(&answer.send).to_string();
        assert!(!logged.contains("hunter2") && logged.contains("***") && logged.contains("ann"), "{logged}");
        assert_eq!(s.request(&answer.send).action, "sign_in");
        assert_eq!(s.request(&answer.send).params["values"]["user"], json!("ann"));
        assert_eq!(s.loggable(&FlowAnswer::default()), json!({"confirmed": false}));
    }

    // spec: EXT-056, EXT-012
    #[test]
    fn ext_056_every_step_has_a_view_and_an_unknown_step_ends_the_flow() {
        let at = |step| SignIn::start("zammad", "a", step, true).unwrap();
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
        assert!(SignIn::start("zammad", "a", FlowStep::OpenUrlAndWait { url: "file:///etc/passwd".into() }, true).is_err());
        assert!(SignIn::start("zammad", "a", FlowStep::OpenUrlAndWait { url: "javascript:alert(1)".into() }, true).is_err());
        let s = SignIn::start("zammad", "a", FlowStep::OpenUrlAndWait { url: "https://idp.example/auth?redirect_uri={redirect_uri}&state={state}".into() }, true).unwrap();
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
        let s = SignIn::start("zammad", "a", FlowStep::OpenUrlAndWait { url: "https://idp.example/auth?s={state}".into() }, true).unwrap();
        let l = s.listener.as_ref().unwrap();
        let (port, state) = (l.loopback.port, l.state.clone());
        let t = std::thread::spawn(move || (get(port, "/?code=evil&state=wrong"), get(port, &format!("/?code=good%2F1&state={state}"))));
        let answer = s.wait_redirect(&AtomicBool::new(false), Duration::from_secs(10)).unwrap();
        assert_eq!(t.join().unwrap(), (400, 200));
        assert_eq!(answer.send.values.unwrap(), json!({"code": {"stored": true}, "redirect_uri": format!("http://127.0.0.1:{port}/")}), "the code is kept, the add-on is told it is stored");
        assert_eq!(answer.secrets.iter().map(|(f, v)| (f.as_str(), v.expose())).collect::<Vec<_>>(), [("code", "good/1")]);
        assert!(answer.send.confirmed);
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
        let params = serde_json::to_value(s.request(&answer.send)).unwrap();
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

    // spec: EXT-094, EXT-018, EXT-019
    #[test]
    fn ext_094_a_password_never_reaches_the_add_on_it_is_kept_in_the_keyring_and_the_add_on_is_told_it_is_stored() {
        let script = Script::new(&[feature::CREDENTIAL_STORED]);
        let host = testkit::host("ext094signin", &script, None);
        let fields = vec![field("user", FieldKind::Text, true), field("token", FieldKind::Password, true)];
        let s = SignIn::start("ext094signin", "acct-1", FlowStep::Input { fields }, true).unwrap();
        let answer = s.answer_input(&json!({"user": "ann", "token": "tok-PASSWORD-094"})).unwrap();
        s.keep(&answer.secrets).unwrap();
        assert_eq!(crate::secrets::addon_secret("ext094signin", "acct-1", "token").unwrap().expose(), "tok-PASSWORD-094", "kept under shale-addon/<id>/<account>/<field>");
        let params = serde_json::to_value(s.request(&answer.send)).unwrap();
        testkit::invoke(&host, params);
        let seen = script.seen(methods::INVOKE);
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["params"]["values"], json!({"user": "ann", "token": {"stored": true}}), "the add-on got a marker, not the password");
        assert!(!script.everything().contains("tok-PASSWORD-094"), "{}", script.everything());
        // a failed keyring keeps nothing and says so; the answer is then not sent
        crate::secrets::pretend_no_keyring(true);
        let kept = s.keep(&answer.secrets);
        crate::secrets::pretend_no_keyring(false);
        assert!(kept.unwrap_err().contains("no system keyring"));
    }

    // spec: EXT-094, EXT-056
    #[test]
    fn ext_094_the_oauth_code_is_kept_in_the_keyring_and_never_sent_to_the_add_on() {
        let script = Script::new(&[feature::CREDENTIAL_STORED]);
        let host = testkit::host("ext094oauth", &script, None);
        let s = SignIn::start("ext094oauth", "acct-2", FlowStep::OpenUrlAndWait { url: "https://idp.example/auth?s={state}".into() }, true).unwrap();
        let l = s.listener.as_ref().unwrap();
        let (port, state) = (l.loopback.port, l.state.clone());
        let t = std::thread::spawn(move || get(port, &format!("/?code=code-OAUTH-094&state={state}")));
        let answer = s.wait_redirect(&AtomicBool::new(false), Duration::from_secs(10)).unwrap();
        assert_eq!(t.join().unwrap(), 200);
        s.keep(&answer.secrets).unwrap();
        assert_eq!(crate::secrets::addon_secret("ext094oauth", "acct-2", "code").unwrap().expose(), "code-OAUTH-094");
        testkit::invoke(&host, serde_json::to_value(s.request(&answer.send)).unwrap());
        let sent = script.everything();
        assert!(!sent.contains("code-OAUTH-094") && sent.contains("\"code\":{\"stored\":true}") && sent.contains("redirect_uri"), "{sent}");
    }

    // spec: EXT-168
    #[test]
    fn ext_168_a_step_that_gives_the_redirect_hands_the_code_to_the_add_on_once_and_keeps_nothing() {
        let step = || FlowStep::OpenUrlAndGive { url: "https://idp.example/auth?redirect_uri={redirect_uri}&state={state}".into(), give: RedirectGive::Code };
        let refused = SignIn::start("ext168", "a", step(), true).err().unwrap();
        assert!(refused.contains("session-secret"), "an add-on that did not negotiate it is refused: {refused}");
        let s = SignIn::start_with("ext168", "acct", step(), false, true).unwrap();
        assert!(matches!(s.view(), View::Browser { .. }), "the browser is opened like any redirect step");
        let l = s.listener.as_ref().unwrap();
        let (port, state) = (l.loopback.port, l.state.clone());
        let t = std::thread::spawn(move || get(port, &format!("/?code=code-GIVE-168&state={state}")));
        let answer = s.wait_redirect(&AtomicBool::new(false), Duration::from_secs(10)).unwrap();
        assert_eq!(t.join().unwrap(), 200);
        assert!(answer.secrets.is_empty(), "the host keeps nothing");
        let got = RedirectAnswer::from_answer(&answer.send, &RedirectGive::Code).unwrap();
        assert_eq!(got.code.unwrap().expose(), "code-GIVE-168");
        assert!(got.redirect_uri.unwrap().contains(&port.to_string()));
        let logged = s.loggable(&answer.send).to_string();
        assert!(!logged.contains("code-GIVE-168") && logged.contains("***"), "{logged}");
    }

    // spec: EXT-168
    #[test]
    fn ext_168_the_single_sign_on_login_token_is_handed_over_and_a_wrong_state_is_refused() {
        let step = FlowStep::OpenUrlAndGive { url: "https://hs.example/sso?redirectUrl={redirect_uri}".into(), give: RedirectGive::LoginToken };
        let s = SignIn::start_with("ext168", "acct", step, false, true).unwrap();
        let l = s.listener.as_ref().unwrap();
        let port = l.loopback.port;
        let t = std::thread::spawn(move || (get(port, "/?loginToken=tok-1&state=wrong"), get(port, "/?loginToken=tok-SSO-168")));
        let answer = s.wait_redirect(&AtomicBool::new(false), Duration::from_secs(10)).unwrap();
        assert_eq!(t.join().unwrap(), (400, 200));
        let got = RedirectAnswer::from_answer(&answer.send, &RedirectGive::LoginToken).unwrap();
        assert_eq!(got.login_token.unwrap().expose(), "tok-SSO-168");
        assert!(!s.loggable(&answer.send).to_string().contains("tok-SSO-168"));
    }

    // spec: EXT-094
    #[test]
    fn ext_094_an_add_on_that_did_not_negotiate_credential_stored_is_sent_no_secret_in_any_form() {
        let fields = vec![field("user", FieldKind::Text, true), field("token", FieldKind::Password, true)];
        let s = SignIn::start("old", "a", FlowStep::Input { fields }, false).unwrap();
        let problems = s.answer_input(&json!({"user": "ann", "token": "hunter2"})).unwrap_err();
        assert_eq!(problems.len(), 1);
        assert!(problems[0].starts_with("TOKEN:") && problems[0].contains("credential-stored") && !problems[0].contains("hunter2"), "{problems:?}");
        // a form with no password still passes, and a browser step is refused before a port is opened
        let plain = SignIn::start("old", "a", FlowStep::Input { fields: vec![field("user", FieldKind::Text, true)] }, false).unwrap();
        assert!(plain.answer_input(&json!({"user": "ann"})).is_ok());
        let e = SignIn::start("old", "a", FlowStep::OpenUrlAndWait { url: "https://idp.example/auth".into() }, false).err().unwrap();
        assert!(e.contains("credential-stored"), "{e}");
        let mut at_form = SignIn::start("old", "a", FlowStep::Done, false).unwrap();
        assert!(at_form.advance(&json!({"step": "open_url_and_wait", "url": "https://idp.example/auth"})).is_err() && at_form.finished(), "the flow stays where it was");
    }

    // spec: EXT-168, EXT-176
    #[test]
    fn ext_168_a_listener_bound_before_the_first_step_is_the_one_of_the_first_browser_step() {
        let reserved = Reserved::bind().unwrap();
        let told = reserved.redirect_uri().to_string();
        let step = FlowStep::OpenUrlAndGive { url: "https://idp.example/auth?redirect_uri=ABC&state={state}".into(), give: RedirectGive::Code };
        let flow = SignIn::start_reserved("matrix", "a", step, false, true, reserved).unwrap();
        assert_eq!(flow.listener.as_ref().map(|l| l.redirect_uri.clone()), Some(told.clone()), "the address the add-on was told");
        let View::Browser { url } = flow.view() else { panic!("a browser view") };
        assert!(url.contains("state=") && !url.contains('{'), "{url}");
        // a step before the browser's keeps it for later, and the one after it takes it
        let reserved = Reserved::bind().unwrap();
        let told = reserved.redirect_uri().to_string();
        let mut flow = SignIn::start_reserved("matrix", "a", FlowStep::Input { fields: vec![] }, false, true, reserved).unwrap();
        assert!(flow.listener.is_none());
        flow.advance(&json!({"step": "open_url_and_give", "url": "https://idp.example/auth?s={state}", "give": "code"})).unwrap();
        assert_eq!(flow.listener.as_ref().map(|l| l.redirect_uri.clone()), Some(told));
    }
}
