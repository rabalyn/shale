### Added

- **The connection broker on Windows** (#1250): sandboxed downloads, calendars, feeds and git sync over https work on Windows again. curl and git run in Shale's AppContainer with no network of their own and reach a server only through the broker, which checks every connection as on Linux and macOS. *Settings, Help* no longer says the broker is missing. Git over ssh has no network on Windows yet (#1257); use the remote's https address.
