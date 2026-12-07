### Fixed

- On Windows, the mail settings show GnuPG's version and your S/MIME certificates again (the version line was blank and gpgsm "had no secret keys", because Windows refuses to start GnuPG's programs inside the sandbox's container). GnuPG's programs now run at the low integrity level, like the rest of GnuPG's runs: they write only into their own folders, but they can still read files of yours and use the network where their policy allows it (SEC-060, SEC-B14).
- On Windows, the signature of a signed S/MIME mail is read and checked again (it said "The S/MIME signature could not be read"), and a GnuPG program that Windows could not start under load is started once more (SEC-043, SEC-060).
- On Windows, the file of the passphrase times (`gpg-agent.conf`) is named with the separators of Windows in the mail settings (MAIL-236).
