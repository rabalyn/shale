//! The form of one login of the registry on Settings → Add-ons (EXT-194): what the person typed, checked before it is saved, and the password
//! on its way into the keyring. The window draws it (`settings/logins.rs`) and puts the saved login into `Config::logins`; nothing here draws.
//!
//! The password goes to the keyring (`shale/login/<id>`) on a thread of its own (a keyring may ask for a password); the login reaches the settings
//! file only after that worked, and the file never holds the password. A blank password of a login that is edited keeps the stored one, except
//! when the address changed: a password is for one server (EXT-042), so it is typed again.

use crate::logins::{self, Login};
use crate::secret::Secret;
use std::sync::mpsc::{Receiver, TryRecvError};

struct Saving {
    rx: Receiver<Result<Result<(), String>, String>>,
    login: Login,
}

/// The login being added or edited.
pub struct LoginForm {
    /// The login is one that is in the settings already (an edit); false: a new login.
    pub editing: bool,
    pub login: Login,
    /// The password as typed; blank: not typed.
    pub password: Secret,
    pub problem: Option<String>,
    original_url: String,
    saving: Option<Saving>,
}

impl LoginForm {
    pub fn new_login() -> LoginForm {
        LoginForm { editing: false, login: Login::default(), password: Secret::default(), problem: None, original_url: String::new(), saving: None }
    }

    pub fn edit(login: &Login) -> LoginForm {
        LoginForm { editing: true, original_url: login.base(), login: login.clone(), password: Secret::default(), problem: None, saving: None }
    }

    /// A save is on its way into the keyring.
    pub fn busy(&self) -> bool {
        self.saving.is_some()
    }

    /// What is wrong with the form, in a sentence; none when it can be saved. `registry` holds the logins that are saved.
    pub fn check(&self, registry: &[Login]) -> Option<String> {
        let others: Vec<&Login> = registry.iter().filter(|l| l.id != self.login.id).collect();
        if let Some(p) = self.login.problem(&others) {
            return Some(p);
        }
        let typed = !self.password.is_empty();
        let address_changed = self.editing && self.login.base() != self.original_url;
        if !self.login.user.trim().is_empty() && !typed && (!self.editing || address_changed) {
            return Some(if address_changed { "The address changed: type the password again.".to_string() } else { "The password is needed for a user name.".to_string() });
        }
        None
    }

    /// Checks the form and starts keeping the typed password in the keyring; `notify` is called when that has ended (to repaint). A problem is put in
    /// [`LoginForm::problem`] and nothing starts. A new login gets its id here, made from its name.
    pub fn save(&mut self, registry: &[Login], notify: impl FnOnce() + Send + 'static) {
        if self.saving.is_some() {
            return;
        }
        if let Some(p) = self.check(registry) {
            self.problem = Some(p);
            return;
        }
        self.problem = None;
        if !self.editing && self.login.id.is_empty() {
            self.login.id = logins::new_id(&self.login.name, registry);
        }
        self.login.name = self.login.name.trim().to_string();
        self.login.url = self.login.base();
        self.login.user = self.login.user.trim().to_string();
        let (id, typed) = (self.login.id.clone(), self.password.clone());
        let rx = crate::jobs::spawn(move || if typed.is_empty() { Ok(()) } else { logins::store(&id, typed.expose()) }, notify);
        self.saving = Some(Saving { rx, login: self.login.clone() });
    }

    /// Takes in the end of the keyring step: the login that is saved, or the reason it was not (in [`LoginForm::problem`]).
    pub fn poll(&mut self) -> Option<Login> {
        let saving = self.saving.take()?;
        match saving.rx.try_recv() {
            Err(TryRecvError::Empty) => {
                self.saving = Some(saving);
                None
            }
            Ok(Ok(Ok(()))) => {
                self.password = Secret::default();
                Some(saving.login)
            }
            Ok(Ok(Err(why))) | Ok(Err(why)) => {
                self.problem = Some(why);
                None
            }
            Err(TryRecvError::Disconnected) => {
                self.problem = Some("The login could not be saved.".to_string());
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn typed(name: &str, url: &str, user: &str, password: &str) -> LoginForm {
        let mut f = LoginForm::new_login();
        f.login = Login { id: String::new(), name: name.into(), url: url.into(), user: user.into() };
        f.password = Secret::new(password);
        f
    }

    fn finish(f: &mut LoginForm) -> Option<Login> {
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            if let Some(l) = f.poll() {
                return Some(l);
            }
            if !f.busy() {
                return None;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the keyring step did not end")
    }

    // spec: EXT-194
    #[test]
    fn ext_194_a_new_login_gets_its_id_from_its_name_and_its_password_goes_to_the_keyring_only() {
        let mut f = typed("Form Server", "https://dav.form194.example/", "ada", "pw-form");
        f.save(&[], || {});
        assert_eq!(f.problem, None);
        let saved = finish(&mut f).expect("saved");
        assert_eq!((saved.id.as_str(), saved.name.as_str(), saved.url.as_str(), saved.user.as_str()), ("form-server", "Form Server", "https://dav.form194.example", "ada"));
        assert_eq!(logins::secret("form-server").as_ref().map(Secret::expose), Some("pw-form"));
        assert!(f.password.is_empty(), "the typed password is not kept");
        assert!(!serde_json::to_string(&saved).unwrap().contains("pw-form"));
        // a second login of the same name gets another id
        let mut g = typed("Form Server", "https://other.form194.example", "bob", "pw-2");
        g.save(std::slice::from_ref(&saved), || {});
        assert_eq!(g.problem.as_deref(), Some("Another login has this name."));
        let mut h = typed("Form server 2", "https://other.form194.example", "bob", "pw-2");
        h.login.id = logins::new_id("Form Server", std::slice::from_ref(&saved));
        assert_eq!(h.login.id, "form-server-2");
        logins::clear("form-server");
    }

    // spec: EXT-194
    #[test]
    fn ext_194_a_blank_password_keeps_the_stored_one_unless_the_address_changed_and_a_refusing_keyring_saves_nothing() {
        assert!(logins::store("form-edit", "pw-kept").is_ok());
        let saved = Login { id: "form-edit".into(), name: "Edit me".into(), url: "https://dav.edit194.example".into(), user: "ada".into() };
        let mut keep = LoginForm::edit(&saved);
        keep.login.name = "Renamed".into();
        assert_eq!(keep.check(std::slice::from_ref(&saved)), None, "a blank password keeps the stored one");
        keep.save(std::slice::from_ref(&saved), || {});
        assert_eq!(finish(&mut keep).map(|l| l.name), Some("Renamed".to_string()));
        assert_eq!(logins::secret("form-edit").as_ref().map(Secret::expose), Some("pw-kept"), "untouched");
        let mut moved = LoginForm::edit(&saved);
        moved.login.url = "https://elsewhere.edit194.example".into();
        assert_eq!(moved.check(std::slice::from_ref(&saved)).as_deref(), Some("The address changed: type the password again."));
        // a new login with a user name needs its password; one with none (a server that needs no login) does not
        assert_eq!(typed("Needs one", "https://dav.edit194.example", "ada", "").check(&[]).as_deref(), Some("The password is needed for a user name."));
        assert_eq!(typed("Needs none", "https://dav.edit194.example", "", "").check(&[]), None);
        // a keyring that refuses: the login is not saved
        let mut refused = typed("No keyring here", "https://dav.edit194.example", "ada", "pw");
        refused.login.id = "no-keyring-form".into();
        refused.save(&[], || {});
        assert_eq!(finish(&mut refused), None);
        assert!(refused.problem.as_deref().is_some_and(|p| p.contains("keyring")), "{:?}", refused.problem);
        logins::clear("form-edit");
    }
}
