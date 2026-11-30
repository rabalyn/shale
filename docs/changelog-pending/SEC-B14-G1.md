### Changed

- **OpenPGP signatures of mail are checked in a throw-away GnuPG home**: Shale exports your public keys and their trust from your GnuPG home once per check, imports them into a temporary home and verifies the message there, so a crafted message can no longer make `gpg` write into your own home (trust database, key imports, random seed). The verdicts and trust levels are unchanged (SEC-063).
