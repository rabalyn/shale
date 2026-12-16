//! The state a shipped add-on starts in (EXT-144, EXT-086): an add-on whose manifest says `default_enabled = true` is switched on **once**,
//! the first time this computer's settings see it installed (the DokuWiki add-on ships so, so `shale import dokuwiki` works out of the box).
//! The step is remembered in the add-on's own table of the settings file (`[addons.<id>] default_applied = true`), so an add-on that the
//! person switched off stays off, and one that was switched on stays on. An add-on that does not ask for it starts off, as before.

use crate::config::Config;
use crate::extension::package::installer::Installer;
use serde_json::{Map, Value};

/// The key in `[addons.<id>]` that says the default was applied.
const APPLIED: &str = "default_applied";

/// Switch on the installed add-ons that ship switched on and were not looked at yet. True when the settings changed (they are to be saved).
pub fn apply(cfg: &mut Config, installer: &dyn Installer) -> bool {
    let mut changed = false;
    for shipped in installer.installed() {
        if !installer.manifest(&shipped.id).is_some_and(|m| m.default_enabled) {
            continue;
        }
        let table = cfg.addons.entry(shipped.id.clone()).or_insert_with(|| Value::Object(Map::new()));
        let Some(table) = table.as_object_mut().filter(|t| !t.contains_key(APPLIED)) else { continue };
        table.insert(APPLIED.to_string(), Value::Bool(true));
        if !cfg.enabled_addons.contains(&shipped.id) {
            cfg.enabled_addons.push(shipped.id.clone());
            cfg.enabled_addons.sort();
        }
        changed = true;
    }
    changed
}

/// [`apply`] for the add-ons of this system (the installer over the data folder).
pub fn apply_system(cfg: &mut Config) -> bool {
    let Some(data) = crate::userdirs::data_dir() else { return false };
    apply(cfg, crate::extension::app::system_installer(&data).as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::app::testkit::{linux, VERSION};
    use crate::extension::package::installer::{installer, Kind};
    use crate::extension::package::store::Store;
    use test_dir::TestDir;

    fn manifest(id: &str, extra: &str) -> String {
        format!("id = \"{id}\"\nversion = \"0.9.0\"\n{extra}\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n")
    }

    // spec: EXT-144, EXT-086
    #[test]
    fn ext_144_an_add_on_that_ships_switched_on_is_switched_on_once_and_the_one_that_does_not_ask_stays_off() {
        let d = TestDir::new("addon-defaults");
        let shipped = d.join("shipped");
        std::fs::create_dir_all(&shipped).unwrap();
        for (id, extra) in [("lively", "default_enabled = true"), ("quiet", "")] {
            std::fs::write(shipped.join(linux().helper_name(id)), b"#!/bin/sh\n").unwrap();
            std::fs::write(shipped.join(format!("shale-source-{id}.toml")), manifest(id, extra)).unwrap();
        }
        let installer = installer(Kind::InApp, Store::new(d.join("data")), linux(), VERSION, shipped);
        let mut cfg = Config::default();
        assert!(apply(&mut cfg, installer.as_ref()));
        assert_eq!(cfg.enabled_addons, ["lively"], "only the add-on that asks is switched on");
        assert!(!cfg.addons.contains_key("quiet"), "nothing is written for the other");
        // looked at once: the person switches it off, and it stays off
        cfg.enabled_addons.clear();
        assert!(!apply(&mut cfg, installer.as_ref()));
        assert!(cfg.enabled_addons.is_empty());
        assert_eq!(cfg.addons["lively"]["default_applied"], true);
    }
}
