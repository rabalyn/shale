### Fixed

- On Windows, calendars, downloads, the update check and other connections made with curl failed with "curl error 35" for many servers, because Windows could not fetch the list of withdrawn certificates from inside Shale's sandbox. Such a connection now works; a certificate that Windows knows as withdrawn is still refused (#1575).
