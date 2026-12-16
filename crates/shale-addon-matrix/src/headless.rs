//! The headless "browser" of the Matrix sign-in tests (CHAT-240): what a person does in a browser, done by
//! `curl` with a cookie jar and a little HTML reading, for the real servers of the test stack where no human clicks. It is test code, built for
//! the crate's own suite of the real stack and, included by path, for the host's (`src/extension/chat/env_tests.rs`), which gives it its `Url`.
//!
//! It is given the address that the sign-in opens (the authorization address of the account service, or the
//! single sign-on address of the homeserver) and does what a person does with it: follows the redirects, fills the
//! login form of the identity provider (Keycloak) with the test user's name and password, presses "Continue"
//! on every page of the account service that has such a button (the page that links a first login to an account,
//! the consent page), and ends at the answer on this computer (`http://127.0.0.1:<port>/…`), which it fetches
//! like a browser, so the sign-in's listener gets it. A page with "Sign in with another account" is not a way
//! forward (the form of `/logout` is skipped), and a page it cannot get past is an error that names the page.
//!
//! It is a test tool for the owner's test stack, not a model of every account service. No test password or code
//! ever appears in an error text: only the host and the path of a page do.

use super::Url;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// How many pages a sign-in may take at most (a wrong password makes the login form come back for ever).
const MAX_PAGES: usize = 30;

/// One answer of a server.
struct Page {
    status: u16,
    location: Option<String>,
    body: String,
}

/// The text of a form as a browser sends it (`application/x-www-form-urlencoded`).
fn form_body(fields: &[(String, String)]) -> String {
    let mut url = Url::parse("http://form.invalid/").expect("a base address");
    url.query_pairs_mut().extend_pairs(fields.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    url.query().unwrap_or_default().to_string()
}

/// The "browser" of one person for one sign-in: its own cookies (a second sign-in of another user must not ride on
/// the account service's session of the first).
pub struct HeadlessBrowser {
    user: String,
    password: String,
    /// the folder of its cookies, removed with it
    dir: PathBuf,
}

impl HeadlessBrowser {
    pub fn new(user: &str, password: &str) -> HeadlessBrowser {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("shale-matrix-browser-{}-{}", std::process::id(), COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)));
        let _ = std::fs::create_dir_all(&dir);
        HeadlessBrowser { user: user.to_string(), password: password.to_string(), dir }
    }

    /// Whether `curl` is there (the tests need it, like the mail tests).
    pub fn available() -> bool {
        Command::new("curl").arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    }

    /// Do what a person does with `start` until the answer arrives on this computer. Ok(the answer's address
    /// without its query) when the listener there took it, else what went wrong.
    pub fn visit(&self, start: &str) -> Result<String, String> {
        let mut url = Url::parse(start).map_err(|_| "the sign-in address is not an address".to_string())?;
        let mut form: Option<Vec<(String, String)>> = None;
        for _ in 0..MAX_PAGES {
            let page = self.fetch(&url, form.take())?;
            match page.status {
                300..=399 => {
                    let location = page.location.ok_or_else(|| format!("a redirect without a place at {}", shown(&url)))?;
                    url = url.join(&location).map_err(|_| format!("a redirect to nowhere at {}", shown(&url)))?;
                    if is_loopback(&url) {
                        // the answer: a browser opens it, and the sign-in's listener replies
                        let reply = self.fetch(&url, None)?;
                        return if reply.status == 200 { Ok(shown(&url)) } else { Err(format!("the listener on this computer answered {}", reply.status)) };
                    }
                }
                200 => {
                    let (action, fields) = next_form(&page.body, &url, &self.user, &self.password)?;
                    url = action;
                    form = Some(fields);
                }
                other => return Err(format!("{other} at {}{}", shown(&url), title_of(&page.body).map(|t| format!(" (“{t}”)")).unwrap_or_default())),
            }
        }
        Err(format!("no end after {MAX_PAGES} pages, the last was {} (a wrong password shows the login again and again)", shown(&url)))
    }

    /// One request, by `curl`: GET, or POST of a form (its text goes in on standard input, so no password is on a command line).
    fn fetch(&self, url: &Url, form: Option<Vec<(String, String)>>) -> Result<Page, String> {
        let jar: PathBuf = self.dir.join("cookies");
        let (head, body): (PathBuf, PathBuf) = (self.dir.join("head"), self.dir.join("body"));
        let mut curl = Command::new("curl");
        curl.args(["-sS", "--max-time", "60", "-A", "Mozilla/5.0 (X11; Linux x86_64) Shale-test", "-b"]).arg(&jar).arg("-c").arg(&jar).arg("-D").arg(&head).arg("-o").arg(&body);
        let text = form.as_ref().map(|fields| form_body(fields));
        if text.is_some() {
            curl.args(["--data-binary", "@-", "-H", "Content-Type: application/x-www-form-urlencoded"]);
        }
        curl.arg(url.as_str()).stdin(if text.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = curl.spawn().map_err(|e| format!("curl did not start: {e}"))?;
        if let (Some(text), Some(mut stdin)) = (&text, child.stdin.take()) {
            use std::io::Write;
            stdin.write_all(text.as_bytes()).map_err(|e| format!("curl did not take the form: {e}"))?;
        }
        let done = child.wait_with_output().map_err(|e| format!("curl did not end: {e}"))?;
        if !done.status.success() {
            return Err(format!("curl failed at {}: {}", shown(url), String::from_utf8_lossy(&done.stderr).trim()));
        }
        let head = shale_fsio::read_to_string(&head).map_err(|e| e.to_string())?;
        let status = head.lines().find(|l| l.starts_with("HTTP/")).and_then(|l| l.split_whitespace().nth(1)).and_then(|s| s.parse().ok()).ok_or("an answer without a status")?;
        let location = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("location")).map(|(_, v)| v.trim().to_string()));
        Ok(Page { status, location, body: String::from_utf8_lossy(&shale_fsio::read(&body).unwrap_or_default()).into_owned() })
    }
}

impl Drop for HeadlessBrowser {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// An address for a message: no query, no fragment (they hold codes and states).
fn shown(url: &Url) -> String {
    format!("{}://{}{}", url.scheme(), url.host_str().unwrap_or(""), url.port().map(|p| format!(":{p}")).unwrap_or_default()) + url.path()
}

fn is_loopback(url: &Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
}

fn title_of(html: &str) -> Option<String> {
    let start = html.find("<title>")? + "<title>".len();
    Some(decode(&html[start..start + html[start..].find("</title>")?]).trim().to_string())
}

// ---------------------------------------------------------------- reading the page

/// `&amp;`, `&quot;`, `&#x2f;` … in an attribute.
fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity.strip_prefix("#x").and_then(|h| u32::from_str_radix(h, 16).ok()).or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok())).and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The attributes of one tag (`<input a="b" c='d' e=f g>`), names in lower case, values decoded.
fn attributes(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let inner = tag.trim_start_matches('<').trim_end_matches('>').trim_end_matches('/');
    let mut rest = inner.trim_start().trim_start_matches(|c: char| !c.is_whitespace());
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return out;
        }
        let name_end = rest.find(|c: char| c == '=' || c.is_whitespace()).unwrap_or(rest.len());
        let name = rest[..name_end].to_ascii_lowercase();
        rest = rest[name_end..].trim_start();
        let Some(after) = rest.strip_prefix('=') else {
            out.push((name, String::new()));
            continue;
        };
        let after = after.trim_start();
        let (value, tail) = match after.chars().next() {
            Some(q @ ('"' | '\'')) => match after[1..].find(q) {
                Some(end) => (&after[1..1 + end], &after[end + 2..]),
                None => (&after[1..], ""),
            },
            _ => {
                let end = after.find(char::is_whitespace).unwrap_or(after.len());
                (&after[..end], &after[end..])
            }
        };
        out.push((name, decode(value)));
        rest = tail;
    }
}

/// The tags of a kind in a piece of HTML, each as its text from `<` to `>` (quotes may hold a `>`).
fn tags<'a>(html: &'a str, kind: &str) -> Vec<&'a str> {
    let mut found = Vec::new();
    let lower = html.to_ascii_lowercase();
    let open = format!("<{kind}");
    let mut from = 0;
    while let Some(at) = lower[from..].find(&open) {
        let start = from + at;
        let after = start + open.len();
        from = after;
        if !lower[after..].starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/') {
            continue;
        }
        let mut quote = None;
        let mut end = None;
        for (i, c) in html[after..].char_indices() {
            match (quote, c) {
                (None, '"' | '\'') => quote = Some(c),
                (Some(q), c) if c == q => quote = None,
                (None, '>') => {
                    end = Some(after + i + 1);
                    break;
                }
                _ => {}
            }
        }
        let Some(end) = end else { break };
        found.push(&html[start..end]);
        from = end;
    }
    found
}

fn get<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

/// The form to submit next on a page, and where it goes: the login form of the identity provider (the one with a
/// password field) gets the user's name and password, any other form with a submit button is pressed as it is.
/// The form of `/logout` ("sign in with another account") is never taken.
fn next_form(html: &str, page: &Url, user: &str, password: &str) -> Result<(Url, Vec<(String, String)>), String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    let mut forms = Vec::new();
    while let Some(at) = lower[from..].find("<form") {
        let start = from + at;
        let end = lower[start..].find("</form>").map_or(html.len(), |e| start + e);
        forms.push(&html[start..end]);
        from = end;
    }
    for form in forms {
        let head = tags(form, "form").first().copied().unwrap_or("");
        let attrs = attributes(head);
        let action = get(&attrs, "action").unwrap_or("");
        if action.contains("logout") {
            continue;
        }
        let target = if action.is_empty() { page.clone() } else { page.join(action).map_err(|_| "a form with a wrong action".to_string())? };
        let mut fields: Vec<(String, String)> = Vec::new();
        let mut login = false;
        for input in tags(form, "input") {
            let input = attributes(input);
            let (Some(name), kind) = (get(&input, "name").filter(|n| !n.is_empty()), get(&input, "type").unwrap_or("text").to_ascii_lowercase()) else { continue };
            let value = get(&input, "value").unwrap_or("");
            match kind.as_str() {
                "password" => {
                    login = true;
                    fields.push((name.to_string(), password.to_string()));
                }
                "text" | "email" if name == "username" => fields.push((name.to_string(), user.to_string())),
                "checkbox" | "radio" => {
                    if input.iter().any(|(n, _)| n == "checked") {
                        fields.push((name.to_string(), if value.is_empty() { "on".to_string() } else { value.to_string() }));
                    }
                }
                "submit" | "button" | "image" | "reset" => {}
                _ => fields.push((name.to_string(), value.to_string())),
            }
        }
        let mut pressed = false;
        for button in tags(form, "button") {
            let button = attributes(button);
            if get(&button, "type").is_some_and(|t| !t.eq_ignore_ascii_case("submit")) {
                continue;
            }
            pressed = true;
            if let Some(name) = get(&button, "name").filter(|n| !n.is_empty()) {
                fields.push((name.to_string(), get(&button, "value").unwrap_or("").to_string()));
            }
            break;
        }
        if login || pressed || fields.iter().any(|(n, _)| n == "csrf") {
            return Ok((target, fields));
        }
    }
    Err(format!("no form to go on with at {}{}", shown(page), title_of(html).map(|t| format!(" (“{t}”)")).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYCLOAK: &str = r#"<html><head><title>Sign in to Shale test SSO</title></head><body>
<form id="kc-form-login" class="x" onsubmit="login.disabled = true; return true;" action="https://sso.example.test/realms/r/login-actions/authenticate?session_code=a&amp;execution=b" method="post" novalidate="novalidate">
<input id="username" name="username" value="" type="text" autocomplete="username" autofocus />
<input id="password" name="password" value="" type="password" autocomplete="current-password" />
<input type="hidden" id="id-hidden-input" name="credentialId" />
<button class="pf-m-primary" name="login" id="kc-login" type="submit">Sign In</button></form></body></html>"#;

    const MAS_CONSENT: &str = r#"<html><head><title>matrix-authentication-service</title></head><body>
<form method="POST" class="cpd-form-root"><input type="hidden" name="csrf" value="CSRF-1" />
  <button
    name=""
    value=""
    type="submit"
    class="cpd-button "
  >Continue</button>
</form>
<form method="POST" action="&#x2f;logout" class="inline-flex"><input type="hidden" name="csrf" value="CSRF-2" />
<input type="hidden" name="kind" value="continue_authorization_grant" />
<button type="submit" class="cpd-button primary">Sign in with a different account</button></form>
<a class="cpd-button" href="http:&#x2f;&#x2f;127.0.0.1:45678&#x2f;?error=access_denied&amp;state=abc">Cancel</a></body></html>"#;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    // spec: CHAT-240
    #[test]
    fn chat_240_the_login_form_gets_the_name_and_the_password_and_keeps_its_hidden_fields() {
        let (action, fields) = next_form(KEYCLOAK, &url("https://sso.example.test/realms/r/auth"), "alice", "pw word&1").unwrap();
        assert_eq!(action.as_str(), "https://sso.example.test/realms/r/login-actions/authenticate?session_code=a&execution=b", "the entities of the action are decoded");
        assert_eq!(fields, vec![("username".into(), "alice".into()), ("password".into(), "pw word&1".into()), ("credentialId".into(), String::new()), ("login".into(), String::new())]);
    }

    // spec: CHAT-240
    #[test]
    fn chat_240_a_consent_page_is_pressed_on_and_the_logout_form_is_skipped() {
        let (action, fields) = next_form(MAS_CONSENT, &url("https://auth.example.test/consent/01ABC"), "alice", "pw").unwrap();
        assert_eq!(action.as_str(), "https://auth.example.test/consent/01ABC", "no action: the page itself");
        assert_eq!(fields, vec![("csrf".to_string(), "CSRF-1".to_string())]);
        let only_logout = r#"<form action="/logout" method="post"><input type="hidden" name="csrf" value="x"/><button type="submit">Out</button></form>"#;
        let error = next_form(only_logout, &url("https://auth.example.test/x"), "a", "b").unwrap_err();
        assert!(error.contains("no form to go on with at https://auth.example.test/x"), "{error}");
    }

    // spec: CHAT-240
    #[test]
    fn chat_240_attributes_entities_and_titles_are_read() {
        let attrs = attributes(r#"<input a="1&amp;2" b='x y' c=z d  e = "q" />"#);
        assert_eq!(attrs, vec![("a".into(), "1&2".into()), ("b".into(), "x y".into()), ("c".into(), "z".into()), ("d".into(), String::new()), ("e".into(), "q".into())]);
        assert_eq!(decode("a&#x2f;b&#47;c&lt;&gt;&quot;&apos; &unknown; & x"), "a/b/c<>\"' &unknown; & x");
        assert_eq!(title_of(KEYCLOAK).as_deref(), Some("Sign in to Shale test SSO"));
        assert_eq!(title_of("<p>none</p>"), None);
        // a '>' inside a quoted attribute does not end the tag
        assert_eq!(tags(r#"<form onsubmit="a>b" action="/x"><input name="n"></form>"#, "form"), [r#"<form onsubmit="a>b" action="/x">"#]);
        assert_eq!(tags("<formal x>", "form"), Vec::<&str>::new(), "a longer tag name is another tag");
        // messages never show a query
        assert_eq!(shown(&url("https://a.example:8448/p/q?code=SECRET#frag")), "https://a.example:8448/p/q");
        assert!(is_loopback(&url("http://127.0.0.1:1/")) && !is_loopback(&url("https://example.org/")));
    }
}
