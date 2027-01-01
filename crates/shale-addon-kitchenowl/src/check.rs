//! "Check the account" (KOW-015, KOW-016): the version of the server, whose token it is and the households. Every line is a text of the
//! add-on's own files (LANG-017); a failure is a line too, so that it can be read in the person's language.

use crate::account::AccountConfig;
use crate::clean;
use crate::lists::households;
use crate::net::{get, Failure, Net};
use crate::version::{self, MIN_API};
use shale_addon_sdk::texts::key;
use shale_source_protocol::{Text, MAX_LIST_NAME};

/// The most characters of the names of the households in one line (EXT-579).
const MAX_NAMES: usize = 500;

/// Why there is no more to say.
fn failure_lines(failure: &Failure) -> Vec<Text> {
    let line: Text = match failure {
        Failure::RefusedKey => key("check-refused").into(),
        Failure::Forbidden(_) => key("check-forbidden").into(),
        Failure::Offline => key("check-offline").into(),
        Failure::Certificate => key("check-certificate").into(),
        Failure::Gone(_) | Failure::NotKitchenOwl => key("check-not-kitchenowl").into(),
        Failure::TooBig | Failure::Server(_) => key("check-server-error").into(),
        Failure::TooOld(version) => key("check-too-old").count("version", *version).count("needed", MIN_API).into(),
        Failure::TooNew => key("check-too-new").into(),
    };
    let mut lines = vec![line];
    if let Some(said) = failure.said() {
        lines.push(key("check-server-said").content("text", said).into());
    }
    lines
}

/// Whose token it is and the households, added to `lines`.
fn who(net: &dyn Net, account: &AccountConfig, lines: &mut Vec<Text>) -> Result<(), Failure> {
    let user = get(net, &account.id, account.base.api("user"))?;
    let name = clean::line(user["name"].as_str().ok_or(Failure::NotKitchenOwl)?, MAX_LIST_NAME);
    lines.push(key("check-user").content("name", &name).into());
    let households = households(net, account)?;
    if households.is_empty() {
        lines.push(key("check-no-households").into());
    } else {
        let names = households.iter().map(|h| h.name.as_str()).collect::<Vec<_>>().join(", ");
        lines.push(key("check-households").content("names", &clean::line(&names, MAX_NAMES)).into());
    }
    Ok(())
}

pub fn run(net: &dyn Net, account: &AccountConfig) -> Vec<Text> {
    let standing = match version::ask(net, account) {
        Ok(standing) => standing,
        Err(failure) => return failure_lines(&failure),
    };
    let mut lines: Vec<Text> = vec![key("check-version").count("version", standing.version).into()];
    if standing.newer {
        lines.push(key("check-newer").into());
    }
    if let Err(failure) = who(net, account, &mut lines) {
        lines.extend(failure_lines(&failure));
    }
    lines
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
