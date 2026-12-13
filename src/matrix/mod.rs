//! The host's part of Matrix (CHAT, ADR-0072, EXT-178, EXT-182): the Matrix backend is the add-on crate `shale-addon-matrix`, which this program links
//! and runs in process (the Linux helper `shale-source-matrix` is the same library out of process). What stays here is what only the host can do:
//! the keyring the crate's session is kept in, the browser and the loopback listener of a sign-in, the checked resolver of the in-process route
//! ([`services`]), the `matrix-*` commands ([`cli`]), the Data usage of the stores ([`usage`]) and the redirect question's words ([`redirects`]).
//! `backend` is the window's seam, which lane L2 replaces by the protocol source (EXT-170).

pub mod backend;
pub mod cli;
pub mod redirects;
pub mod services;
pub mod usage;

pub use shale_addon_matrix::accounts;

/// The folder of the accounts' files of this person: `<data>/shale/matrix`.
pub fn default_root() -> std::path::PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("matrix")
}
