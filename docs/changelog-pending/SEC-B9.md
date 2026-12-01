### Security

- **Updater hardening**: a release version and download address are validated as plain names, the downloaded file is verified and unpacked from one read and checked again before it is installed, downloads are kept in a private folder of the data folder, an update replaces only the files Shale put in place, older releases are not installed, and the manual install command no longer runs a user-writable file as root (UPD-026 to UPD-030).
