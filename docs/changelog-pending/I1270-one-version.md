### Changed

- Shale and every add-on that ships with it now carry one version number. The add-ons were at 0.1.0 while Shale was at 0.9.0, and an add-on package whose version is not Shale's is not installed; now the add-ons, the protocol crate and Shale all have the version of the release, and a new check tag or release raises all of them together (#1270).

### Internal

- The version lives once, in `[workspace.package]` of the root `Cargo.toml`; every shipped crate says `version.workspace = true` and the `manifest.toml` of each add-on has the same version. A test (`tests/one_version.rs`) keeps it so, and `scripts/make-tag.sh` and `scripts/make-release.sh` bump the one version, every manifest and the matching `Cargo.lock` entries (#1270).
