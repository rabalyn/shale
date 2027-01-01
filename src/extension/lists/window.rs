//! What the host side reads of the window's add-ons (the settings, the manifests, the running helpers) and the icon pack of a package.

use super::{AccountInput, AddonInput, Lists, PackFile};
use crate::extension::accounts::{logins, model};
use crate::extension::app::target::record_of;
use crate::extension::app::AddonsApp;
use crate::extension::texts::package_of;
use crate::icon_pack::Pack;
use crate::logins::Login;
use serde_json::{Map, Value};
use std::sync::Arc;
use std::time::Duration;

/// The add-on's setting that switches the pictures of its pack off (EXT-575).
const PICTURES_SETTING: &str = "pictures";

/// What the inputs were last made from: they are made again only when one of these changed.
pub struct Seen {
    installed: u64,
    addons: Map<String, Value>,
    logins: Vec<Login>,
    enabled: Vec<String>,
}

impl Seen {
    fn is(&self, installed: u64, addons: &Map<String, Value>, registry: &[Login], enabled: &[String]) -> bool {
        self.installed == installed && self.addons == *addons && self.logins == registry && self.enabled == enabled
    }
}

impl Lists {
    /// The window's call, once a frame: see [`Lists::configure`] and [`Lists::poll`]. `now` is in Unix seconds.
    pub fn tick(&mut self, app: &AddonsApp, addons: &Map<String, Value>, registry: &[Login], enabled: &[String], now: i64) -> Option<Duration> {
        let installed = app.installed_generation();
        if !self.seen.as_ref().is_some_and(|s| s.is(installed, addons, registry, enabled)) {
            self.configure(inputs(app, addons, registry, enabled));
            self.seen = Some(Seen { installed, addons: addons.clone(), logins: registry.to_vec(), enabled: enabled.to_vec() });
        }
        self.poll(now, &|addon| app.negotiated_has(addon, shale_source_protocol::feature::SHARED_LISTS))
    }
}

fn inputs(app: &AddonsApp, addons: &Map<String, Value>, registry: &[Login], enabled: &[String]) -> Vec<AddonInput> {
    let mut out = Vec::new();
    for shipped in app.installed().into_iter().filter(|s| enabled.contains(&s.id)) {
        let Some(manifest) = app.manifest(&shipped.id) else { continue };
        let Some(decl) = &manifest.shared_lists else { continue };
        let accounts = model::read(addons, &shipped.id).into_iter().map(|a| AccountInput { record: record_of(&logins::resolve(&a, registry), Some(&manifest)), id: a.id, name: a.name }).collect();
        let pictures = addons.get(&shipped.id).and_then(|t| t.get(PICTURES_SETTING)).and_then(Value::as_bool) != Some(false);
        let pack = manifest.icon_pack.as_ref().filter(|_| pictures).and_then(|p| Some(PackFile { package: package_of(app.installer(), &shipped.id)?, name: p.file.clone() }));
        out.push(AddonInput {
            id: shipped.id.clone(),
            name: decl.name.clone(),
            icon: decl.icon.clone(),
            refresh: decl.refresh_seconds(),
            write: (!decl.write.is_empty()).then_some(decl.repeats),
            accounts,
            pack,
            installed: app.installed_generation(),
        });
    }
    out
}

/// Reads and checks a pack (EXT-574); what is left out is named in the log. The package hands out only a plain file of
/// its own, and [`Pack::read`] refuses one over 512 KiB.
pub fn read_pack(addon: &str, file: &PackFile) -> Option<Arc<Pack>> {
    let Some(bytes) = file.package.file(&file.name) else {
        tracing::warn!(extension = %addon, "the icon pack is not read: it is not a plain file of the package");
        return None;
    };
    match Pack::read(&bytes) {
        Ok((pack, left_out)) => {
            left_out.iter().for_each(|l| tracing::warn!(extension = %addon, "the picture {} of the icon pack is left out: {}", l.name.escape_debug(), l.why.escape_debug()));
            Some(Arc::new(pack))
        }
        Err(why) => {
            tracing::warn!(extension = %addon, "the icon pack is left out: {}", why.escape_debug());
            None
        }
    }
}
