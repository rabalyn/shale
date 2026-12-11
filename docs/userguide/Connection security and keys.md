---
title: Connection security and keys
language: en
created: 2026-12-04T12:24:32+01:00
---
Which keys and connections protect your data against a future quantum computer, and what you can do about it. Back to [[Start here]].

> [!note] No break has happened
> Nobody has broken RSA, elliptic curves or Ed25519. The worry is **harvest now, decrypt later**: someone records encrypted traffic or stores encrypted mail today and decrypts it years later, when a quantum computer exists. What is *recorded* today is the exposure; a login or a signature only has to be safe at the moment it is made. The advisory of the NSA of 2 December 2026 asks for a faster move to post-quantum cryptography for this reason.

# The recommendation

Choose in this order:

1. **A hybrid, where both sides support it.** A hybrid joins a classical method with a post-quantum one, so the result is safe as long as either holds. Examples are below.
2. **A pure post-quantum key, only where the other side clearly supports it.** A key the other side cannot use protects nothing, and mail encrypted to it cannot be read.
3. **Otherwise a classical fallback**: RSA of at least 3072 bits (4096 preferred) or Ed25519 / Curve25519. No RSA-2048 or smaller. This protects against today's attacks. It does **not** protect against recorded traffic being decrypted later.

# What Shale does by itself

- **Mail and Chat.** The connections of [[Mail]] (IMAP, SMTP and the OAuth2 sign-in) and of [[Chat]] (Matrix) use the hybrid key exchange X25519MLKEM768 first. A server that does not know it still connects, with X25519. You do not set anything.
- **Calendar, downloads and the update check.** [[Calendar]] servers (CalDAV), downloads and the check of [[Updates]] go through the `curl` of your system. They are post-quantum only if the TLS library of your system offers it: OpenSSL 3.5 or newer does, with X25519MLKEM768 by default. On Windows and macOS it depends on the system and its version; Shale cannot say for you.
- **Git sync.** [[Git sync]] uses the `git` and OpenSSH of your system. OpenSSH 9.0 or newer uses the hybrid `sntrup761x25519-sha512` by default, and OpenSSH 10.0 or newer prefers `mlkem768x25519-sha256`. Keep OpenSSH up to date, and the same goes for a git server that you run yourself.

# What you choose

- **The login key for git sync.** The sign-in wizard of [[Turn on sync]] makes an **Ed25519** key. A login key only signs, so recorded traffic gives nothing away that could be used later to forge it, and the connection's key exchange, which protects the content, is the hybrid above. A quantum computer of the future could, however, work out the private key from the public key and sign in with it for as long as the server still accepts that key. RSA-4096 would add nothing over Ed25519 here. When OpenSSH and your git server offer post-quantum (or hybrid) login keys, make a new key and remove the old one from the server.
- **Mail signing and encryption.** [[Mail]] uses your own GnuPG (`gpg`, `gpgsm`) keys. Encrypted mail that lies on servers for years is the largest harvest-now-decrypt-later exposure of all. GnuPG 2.5 can make hybrid encryption keys (ML-KEM together with X25519); a recipient needs a GnuPG that understands them, so ask first and keep a classical key as the fallback (step 3). An RSA key for mail should be 3072 bits or more. Shale has not tested hybrid GnuPG keys yet.
- **Matrix end-to-end encryption.** The encryption of the messages inside a room (Olm and Megolm, see [[Chat]]) is built on X25519 and Ed25519. There is no post-quantum version of it yet, so the hybrid transport above protects the connection to the server, not the end-to-end layer.
- **Updates.** New releases are signed with Ed25519, which is fine until a quantum computer exists. A hybrid signature is planned.

# In short

| Where | Today | What to do |
|---|---|---|
| Mail and Matrix connections | Hybrid first, X25519 fallback | Nothing |
| CalDAV, downloads, update check | Depends on the system's TLS library | Keep the system up to date (OpenSSL 3.5 or newer) |
| Git sync connection | Depends on OpenSSH (9.0 hybrid, 10.0 ML-KEM) | Update OpenSSH |
| Git login key | Ed25519 | Keep it; replace it with a post-quantum key once your server supports one |
| Mail with GnuPG | Your own keys | Hybrid if the recipient can read it, else RSA 3072 or more, or Curve25519 |
| Matrix messages in a room | X25519 and Ed25519, no post-quantum yet | Nothing to choose |

See also the [[Glossary]] for the terms.
