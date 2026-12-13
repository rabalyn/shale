//! The way from the calendar store to the add-ons (EXT-195): [`HostLink`] is the store's [`AddonLink`] over the extension host's runner
//! (`extension::app::runs`). A call is made on the window's thread and used on a job's; the add-on is started for it and ends with it. The feature `calendar`
//! does not use the feature `extension`: this file, the shell's, joins them.

use super::ShaleApp;
use crate::calendar::store::{AddonCall, AddonLink, CalendarAccount, Synced, Unavailable, STOPPED as LOAD_STOPPED};
use crate::extension::app::runs::{Collected, Down, RunCall, Runner, STOPPED};
use crate::i18n::tr_args;
use serde_json::Value;
use shale_source_protocol::{feature, Family};
use std::sync::Arc;

/// What a calendar of an add-on needs the add-on to speak (EXT-192).
const NEEDS: [&str; 2] = [feature::ITEM_VERSIONS, feature::ITEM_WRITE];

pub(crate) struct HostLink(pub(crate) Runner);

struct Call(RunCall);

impl AddonLink for HostLink {
    fn call(&self, addon: &str, account: &str) -> Result<Box<dyn AddonCall>, String> {
        Ok(Box::new(Call(self.0.call(addon, account, &NEEDS)?)))
    }

    fn accounts(&self) -> Vec<CalendarAccount> {
        self.0.accounts_of(Family::Icalendar).into_iter().map(|(addon, account)| CalendarAccount { addon_name: crate::extension::app::page::name_of(&addon), addon, account: account.id, name: account.name }).collect()
    }

    fn unavailable(&self, addon: &str) -> Option<Unavailable> {
        let name = crate::extension::app::page::name_of(addon);
        let args = [("name", name.as_str())];
        self.0.down(addon).map(|down| match down {
            Down::NotInstalled => Unavailable { note: tr_args("calendar-addon-missing", &args), addon: addon.to_string(), button: tr_args("addon-page-missing-button", &args) },
            Down::Off => Unavailable { note: tr_args("calendar-addon-off", &args), addon: addon.to_string(), button: tr_args("addon-page-off-button", &args) },
        })
    }
}

/// The store says STOPPED in its own word: the one the poll of a load knows.
fn stopped(e: String) -> String {
    if e == STOPPED {
        LOAD_STOPPED.to_string()
    } else {
        e
    }
}

impl AddonCall for Call {
    fn sync(&mut self, collection: &str, token: Option<&str>, cancel: &crate::busy::Cancel) -> Result<Synced, String> {
        let Collected { reset, upserts, deletes, cursor } = self.0.sync(collection, token, cancel).map_err(stopped)?;
        Ok(Synced { reset, upserts, deletes, cursor })
    }

    fn invoke(&mut self, action: &str, params: Value) -> Result<Value, String> {
        self.0.invoke(action, params)
    }
}

impl ShaleApp {
    /// At the start: the calendar store reaches the add-ons through the runner of the extension host (EXT-195).
    pub(crate) fn install_calendar_link(&mut self) {
        self.calendar.set_link(Arc::new(HostLink(self.addons_app.runner())));
    }
}
