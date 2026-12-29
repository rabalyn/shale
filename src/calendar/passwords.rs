//! The calendar side of the keyring: a CalDAV calendar is a password-bearing account for `secrets`
//! (`load_passwords`, `for_file`), which itself knows no calendar type (EXT-040).

use crate::calendar::store::{CalendarSource, SourceKind};
use crate::secret::Secret;
use crate::secrets::PasswordAccount;

impl PasswordAccount for CalendarSource {
    fn login(&mut self) -> Option<(&str, &str, &mut Secret)> {
        match &mut self.kind {
            SourceKind::Caldav { url, username, password } => Some((url, username, password)),
            SourceKind::Local { .. } | SourceKind::Addon { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(kind: SourceKind) -> CalendarSource {
        CalendarSource { id: "c".into(), name: "c".into(), color: "#000000".into(), enabled: true, sync_minutes: 15, kind }
    }

    // spec: EXT-040
    #[test]
    fn a_caldav_calendar_has_a_login_and_a_local_file_has_none() {
        let mut dav = source(SourceKind::Caldav { url: "https://dav.example.com/cal/".into(), username: "ada".into(), password: "pw".into() });
        let (url, user, password) = dav.login().expect("a login");
        assert_eq!((url, user, password.expose()), ("https://dav.example.com/cal/", "ada", "pw"));
        password.clear();
        assert!(matches!(&dav.kind, SourceKind::Caldav { password, .. } if password.expose().is_empty()), "the password is the calendar's own");
        let mut local = source(SourceKind::Local { file: std::path::PathBuf::from("a.ics") });
        assert!(local.login().is_none());
    }
}
