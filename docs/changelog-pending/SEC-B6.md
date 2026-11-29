### Security

- **Reading S/MIME mail is checked in a private copy of the GnuPG home**: opening a signed mail no longer asks about trusting a certificate authority, no longer imports the mail's certificates into the keyring and no longer fetches revocation lists from addresses named in a certificate; only certificates with a validated chain to a trusted root are offered for encrypting (SEC-043).
- **OpenPGP status lines are read from a private status file**, and names of signers are shown on one plain line; a signature on only part of a mail no longer says "trusted" (SEC-043).
- **An answer to an encrypted mail starts encrypted**, and sending it unencrypted asks first (MAIL-244).
- **Address completion learns only the people you wrote to**, not every sender (MAIL-245).
- **Mail store and IMAP checks**: a fetch keeps only the messages that were asked for, and a folder whose directory name is already used by another folder (case, device names) is refused instead of written into (SEC-044).
- **S/MIME reading works with keyboxd**: signed mails verify as trusted and certificates are offered for encrypting also when GnuPG keeps them in keyboxd (`use-keyboxd`); a signature that was checked without a revocation list says so in the signature strip (SEC-053).
