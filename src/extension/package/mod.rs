//! Packages and installing (ADR-0056 decisions 8, 9, 11 and 13 and "Decisions of 2026-12-04"; EXT-026 to EXT-030,
//! EXT-032, EXT-036, EXT-037, EXT-081 to EXT-083; #1028): the host side of the packages; the page of Settings → Add-ons is the app's.
//!
//! * [`target`]: the `<os>-<arch>` of a package and its Rust triples.
//! * [`file`]: one package file, hostile until checked: size, checksum, the owner's signature, a safe unpacking, the
//!   manifest against the file name, the helper.
//! * [`compat`]: the same tag, the protocol range, and what an update adds (the re-consent of EXT-028).
//! * [`index`]: the signed, expiring `addons.json`, the only list an add-on is installed from.
//! * [`state`]: the add-ons state (the installed versions, the last index version seen).
//! * [`store`]: the program folders and the atomic install.
//! * [`installer`]: the trait, the in-app installer and the one of a build that ships its add-ons.
//!
//! The app lists what is installed or shipped and finds the helper to start ([`state`], [`store`]'s reading half,
//! [`installer`]'s `installed`, `helper`, `manifest` and `ships`, EXT-086). Nothing downloads the files yet: the signed
//! package and index ([`file`], [`compat`], [`index`]) and the installing half of the store and the installer are built for
//! tests only until the download of #1028 is written (EXT-027); the page of Settings → Add-ons and the vault's `requires`
//! list (EXT-029) are the app's (`super::app`).

pub mod cached;
pub mod installer;
pub mod state;
pub mod store;
pub mod target;

// the download of #1028 (EXT-027) makes these live
#[cfg(test)]
pub mod compat;
#[cfg(test)]
pub mod file;
#[cfg(test)]
pub mod index;

/// Whether `id` is an add-on id: `a-z`, `0-9`, `-` and `_`, as `ProcessLauncher::new` wants it (it becomes a folder name).
pub fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

#[cfg(test)]
mod package_tests;
