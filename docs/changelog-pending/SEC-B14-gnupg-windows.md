### Fixed

- On Windows, the signature of a signed S/MIME mail is read and checked (it said "The S/MIME signature could not be read"), and a GnuPG program that Windows could not start under load is started once more (SEC-043, SEC-060).
- On Windows, GnuPG's version and folders are asked for at the low integrity level, because Windows refuses to start GnuPG inside the sandbox's container. At that level GnuPG writes only where programs of low integrity may, but it can read your files and use the network. Signing and decrypting with your own keys run without a sandbox on Windows, because GnuPG writes into its own folder (SEC-060).
- On Windows, the file of the passphrase times (`gpg-agent.conf`) is named with the separators of Windows in the mail settings (MAIL-236).
