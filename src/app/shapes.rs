//! The window's side of the shape sets (ADR-0082): which add-on packages ship sets, and the step that keeps the catalogue loaded.

use super::{Modal, ShaleApp};
use crate::extension::package::installer::{data_dir, Installer};
use crate::shapes::makers::Lookup;
use crate::shapes::{Now, Package, Packages};
use shale_source_protocol::usable_shape_sets;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The folder of a package that holds its sets (SHAPE-001).
const DIR: &str = "shapes";

/// What the installed add-ons ship (SHAPE-001), of those in `enabled` only when it is given; one without `[[shape_sets]]`
/// is no package.
fn packages(installer: &dyn Installer, enabled: Option<&[String]>) -> Vec<Package> {
    installer
        .installed()
        .into_iter()
        .filter(|s| enabled.is_none_or(|on| on.contains(&s.id)))
        .filter_map(|s| {
            let decls = installer.manifest(&s.id)?.shape_sets;
            if decls.is_empty() {
                return None;
            }
            let (good, refused) = usable_shape_sets(&decls);
            let sets = good.into_iter().map(|d| (d.id.clone(), d.name.clone())).collect();
            Some(Package { dir: data_dir(installer, &s.id, DIR), addon: s.id, sets, refused })
        })
        .collect()
}

/// Where an export of the vault at `root` asks who made a shape (SHAPE-113): every installed add-on, on or off, and the vault.
pub(crate) fn makers_lookup(installer: &dyn Installer, root: &Path) -> Arc<Lookup> {
    Arc::new(Lookup::new(root.to_path_buf(), packages(installer, None)))
}

impl ShaleApp {
    /// [`makers_lookup`] for the open vault, with what the shelf has read already.
    pub(crate) fn shape_makers(&self) -> Arc<Lookup> {
        let root = self.vault.as_ref().map_or_else(PathBuf::new, |v| v.root.clone());
        let installer = self.addons_app.installer();
        match self.addons_app.shapes.settled_makers() {
            Some(read) => Arc::new(Lookup::seeded(root, packages(installer, None), read.clone())),
            None => makers_lookup(installer, &root),
        }
    }

    /// An export dialog that was made before the shelf had read the libraries gets them now: its page count needs them.
    fn seed_export_dialog(&mut self) {
        let waits = matches!(&self.modal, Some(Modal::Export(d)) if d.opts.shape_makers.known().is_none());
        if !waits || self.addons_app.shapes.settled_makers().is_none() {
            return;
        }
        let makers = self.shape_makers();
        if let Some(Modal::Export(d)) = &mut self.modal {
            d.opts.shape_makers = makers;
        }
    }

    /// Every frame, free when nothing changed (SHAPE-026).
    pub(crate) fn shapes_tick(&mut self, ctx: &eframe::egui::Context) {
        let focused = ctx.input(|i| i.focused);
        let generation = self.addons_app.installed_generation();
        let ctx = ctx.clone();
        // (taken out for the step: its packages are asked of the installer that lies beside it)
        let mut shelf = std::mem::take(&mut self.addons_app.shapes);
        let (installer, enabled) = (self.addons_app.installer(), &self.cfg.enabled_addons);
        let now = Now { vault: self.vault.as_ref().map(|v| v.root.as_path()), enabled, installed: generation, focused };
        shelf.tick(now, || Packages { on: packages(installer, Some(enabled)), installed: packages(installer, None) }, &self.busy, move || ctx.request_repaint());
        self.addons_app.shapes = shelf;
        self.seed_export_dialog();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::package::installer::{BundledInstaller, Kind};
    use crate::extension::package::target::Target;

    // spec: SHAPE-001
    #[test]
    fn shape_001_the_sets_of_the_add_ons_that_are_on_are_found_beside_their_helper() {
        let dir = test_dir::TestDir::new("shape-packages");
        let target = Target::current().expect("a system with packages");
        let manifest = "id = \"drawings\"\nversion = \"1\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n[[shape_sets]]\nid = \"it\"\nname = \"IT\"\ndir = \"shapes/it\"\n[[shape_sets]]\nid = \"bad\"\nname = \"B\"\ndir = \"../x\"\n";
        crate::fsutil::write_atomic(&dir.join(target.helper_name("drawings")), b"helper").unwrap();
        crate::fsutil::write_atomic(&dir.join("shale-source-drawings.toml"), manifest.as_bytes()).unwrap();
        let installer = BundledInstaller::new(Kind::MacBundle, dir.to_path_buf(), "0.1.0", target);
        let on = vec!["drawings".to_string()];
        let found = packages(&installer, Some(&on));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].addon, "drawings");
        assert_eq!(found[0].dir, Some(dir.join("shale-source-drawings.shapes")));
        assert_eq!(found[0].sets, [("it".to_string(), "IT".to_string())]);
        assert_eq!(found[0].refused.len(), 1);
        assert!(packages(&installer, Some(&[])).is_empty(), "switched off");
        assert_eq!(packages(&installer, None).len(), 1, "its makers are still known");
    }
}
