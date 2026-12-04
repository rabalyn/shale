//! Packages and installing (ADR-0056 decisions 8, 9, 11 and 13 and "Decisions of 2026-12-04"; EXT-026 to EXT-030,
//! EXT-032, EXT-036, EXT-037, EXT-081 to EXT-083; #1028 part 1): the host side, without a page of Settings → Add-ons.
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
//! Nothing downloads the files yet and nothing draws them: the page of Settings → Add-ons and the vault's `requires` list
//! (EXT-029) are part 2. Built for tests only, like [`super`].

pub mod compat;
pub mod file;
pub mod index;
pub mod installer;
pub mod state;
pub mod store;
pub mod target;

#[cfg(test)]
mod package_tests;
