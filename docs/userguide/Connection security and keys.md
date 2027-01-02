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
- **Which servers Chat reaches.** The Matrix add-on of [[Chat]] talks only to the Matrix server you signed in to, the server it names as its home (the `.well-known` of a server name), and the account service that server announces for the sign-in. A redirect to any other server asks you first, the way the connections below do (the question names Matrix and both servers; with no answer the request fails and says what to approve), and a server you allowed gets no login; "This is the new address of my server" moves the account's server. A server name whose `.well-known` names a different server as its home asks before you sign in there: answer "Sign in through ...", then sign in again. The account-management page of the server is opened by your browser only, so it is not on the list. A redirect never takes your login to another server, goes from https to plain http, or runs on for more than ten hops. If a server turns out to be on the internet, the servers it names must be too (a server in your own network may name servers in your network). Pictures and files that a server wants to send from another address (a media server or a content network) ask the same question once (a media server or a content network you allow is followed without your login), unless the server named that address for the sign-in.
- **Calendar, downloads and the update check.** [[Calendar]] servers (CalDAV), downloads and the check of [[Updates]] go through the `curl` of your system. They are post-quantum only if the TLS library of your system offers it: OpenSSL 3.5 or newer does, with X25519MLKEM768 by default. On Windows and macOS it depends on the system and its version; Shale cannot say for you.
- **Git sync.** [[Git sync]] uses the `git` and OpenSSH of your system. OpenSSH 9.0 or newer uses the hybrid `sntrup761x25519-sha512` by default, and OpenSSH 10.0 or newer prefers `mlkem768x25519-sha256`. Keep OpenSSH up to date, and the same goes for a git server that you run yourself.

# What you choose

- **The login key for git sync.** The sign-in wizard of [[Turn on sync]] makes an **Ed25519** key. A login key only signs, so recorded traffic gives nothing away that could be used later to forge it, and the connection's key exchange, which protects the content, is the hybrid above. A quantum computer of the future could, however, work out the private key from the public key and sign in with it for as long as the server still accepts that key. RSA-4096 would add nothing over Ed25519 here. When OpenSSH and your git server offer post-quantum (or hybrid) login keys, make a new key and remove the old one from the server.
- **Mail signing and encryption.** [[Mail]] uses your own GnuPG (`gpg`, `gpgsm`) keys. Encrypted mail that lies on servers for years is the largest harvest-now-decrypt-later exposure of all, so this is the choice that matters most. In this order:
  1. **A hybrid key**, if the people you write to can read one. GnuPG 2.5 makes it with `gpg --quick-gen-key "Name <you@example.org>" pqc`: a normal Ed25519 key for signing and an encryption subkey that joins ML-KEM with X25519 (the other combinations, with X448 or Brainpool, are chosen in `gpg --full-gen-key --expert` or `--edit-key`, `addkey`). Shale lists such a key, finds it for an address, encrypts to it and decrypts with it like any other; this was tested with GnuPG 2.5.24.
  2. **Ed25519 with Curve25519** (the default of `gpg --quick-gen-key`), or **RSA of 4096 bits** (3072 at least). No RSA-2048 or smaller: Shale puts a short hint under such a key in Accounts… and does nothing else about it.
  A hybrid key only protects mail **to the people who have one**: mail you write is encrypted to the *recipient's* key, so a recipient with an Ed25519 or RSA key is still protected only classically, however good your key is. Your own hybrid key protects the mail others write to you. Which programs read it: GnuPG 2.5 and newer, in the format GnuPG calls Kyber (the LibrePGP format). The OpenPGP standard has its own, different post-quantum format (RFC 9980); `gpg` makes and reads that one only with `--allow-9980` (`pqc9980`), and GnuPG's own documentation recommends the LibrePGP format for people who only want protection. A program that has only one of the two formats cannot read mail of the other. Shale could not check which mail programs support which format, so **ask your correspondents** what their program reads before you give them a hybrid key, and keep a classical key as well (step 2).
- **Matrix end-to-end encryption.** The encryption of the messages inside a room (Olm and Megolm, see [[Chat]]) is built on X25519 and Ed25519. There is no post-quantum version of it yet, so the hybrid transport above protects the connection to the server, not the end-to-end layer.
- **Updates.** New releases are signed with Ed25519, which is fine until a quantum computer exists. A hybrid signature is planned.

# Where a connection may go

Each connection of Shale (a calendar, a feed account, Paperless, a git server, an add-on's account) reaches only the server you set for it. Your login goes to that server and to no other.

Sometimes a server answers "this is now at another address". Shale does not follow that silently. The first time it happens for a connector, a question names the connector, the old server and the new one:

- **Allow redirects to the new server for this connector.** Shale follows the redirect, without your login and without sending any data (a request that carries data, such as saving a calendar entry, is never sent again to another server this way).
- **This is the new address of my server.** The address in your settings changes to the new server, and your login goes there from now on. Pick this only when you know the server moved.
- **Refuse.** Nothing is sent. This is also what happens when nobody can answer, for example in a background sync: it fails, and the message says what to approve. When you answer **Refuse** yourself, Shale does not ask about that server again until it restarts (a background sync only fails with its message); *Settings, Data* has an **Ask again** button to bring the question back.

What you allowed is listed in Settings, Data, under *Servers a connection may be sent on to*; **Remove** takes an entry away again. For an add-on, an allowed server is added to the servers that add-on may reach. When you remove the add-on's account, what you allowed for it is forgotten.

A DNS alias (a name that points to another name) is not a redirect: only the server's own answer "go to this address" is.

# How curl and git reach the network

The programs Shale starts to talk to a server (curl for calendars, downloads and the update check, git for sync) run in a sandbox that has **no network at all and cannot look up a name**. Shale makes the connection for them: a small helper of Shale (started for each run, with no access to your files or your keys) looks up the name, checks it against the list of servers that connection may reach (the same lists as above), and passes the bytes through. The encryption stays between the program and the server, so the helper never sees a password or a certificate. When the program ends, the helper ends with it.

For you this changes nothing to set up: the same servers, the same questions about redirects, and the connections show up in the log as before. Your system's proxy is used by the helper; the program itself sees no proxy setting. These can show up:

- **A program that is too old.** This needs curl 7.84.0 (June 2022) or newer and git 2.47.0 or newer (git 2.47.0, October 2024, is the release that fixed the path of a SOCKS proxy on a unix socket, as its release notes say). With an older one Shale does not connect and says which program to update; it never falls back to a connection without the check.
- **Ubuntu 23.10 and newer.** AppArmor keeps user namespaces from Shale there, so the programs it starts in its sandbox (git, curl, pandoc) end at once. Sync, downloads and the Word import and export do not work on such a system yet.
- **What the programs read of `/etc`.** curl and git do not get the whole `/etc` folder (it holds, besides the settings they need, files such as `shadow` and private keys). curl reads the files of the loader and the time zone and the system's certificate folders (`ssl/certs`, `pki/tls/certs`, `pki/ca-trust`, `ca-certificates` and the settings of OpenSSL and the crypto policy); git reads the same files and, for what it does, `gitconfig`, `gitattributes` and, over ssh, the system's `ssh_config`, `ssh_known_hosts` and the account files (`passwd`, `group`, `nsswitch.conf`). Only the Git LFS transfer, which looks up names itself, also reads the files of the name lookup (`resolv.conf`, `hosts` and the like). A certificate file in another place goes in the variable `SSL_CERT_FILE`, or, for git, in your **own** git settings (`http.sslCAInfo`, read only by the steps that use https); a file that a repository's own settings name is not read. Kerberos (`/etc/krb5.conf`) is not read. If a certificate check fails and Shale finds no certificate folder at all, the message lists the places it looked at and names `SSL_CERT_FILE`.
- **If the helper cannot start** (for example, no temporary folder), the program does not run and the message says why.
- **Git LFS goes through the helper too.** Shale sends and fetches LFS files itself, with curl through the same helper; the program `git-lfs` gets no network. It asks the Git LFS server of your remote (also over ssh, as git-lfs does), and a server may name another host for the files, such as an object storage: that host is allowed for those files only, over https, and never gets your login. A downloaded file is put in place only when its size and SHA-256 are right, and commits are not pushed when one of their files is not on the server. What Shale's transfer does not do: custom transfer agents, the pure ssh transfer of git-lfs and resuming half a file. It does use these git settings, as git itself does: a private certificate authority and a client certificate (`http.sslCAInfo`, `http.sslCAPath`, `http.sslCert`, `http.sslKey` in your **own** or the system's git settings, or `GIT_SSL_CAINFO` and `GIT_SSL_CAPATH`; the client certificate only to the LFS server itself; an authority set for this server alone is not used for another host, one set for every server is) and every line of `http.extraheader` (to the LFS server alone). When an LFS server redirects a download to another public https host, Shale follows it without asking and sends neither your login nor extra headers there; the file is checked against its size and SHA-256. Two limits:

  - Certificates are always checked, whatever `http.sslVerify` or `GIT_SSL_NO_VERIFY` says. For a server with a private certificate, name it in `http.sslCAInfo` of your own git settings.
  - Only the LFS server's own machine may be on your local network. A storage service that runs there at another port (for example MinIO next to Forgejo) works when the server names it by the same host name, over https; it never gets your login. If the server sends files to another machine in your network, or a server on this computer sends them to another port, let it deliver them itself: switch off direct delivery from the storage (`SERVE_DIRECT` in Forgejo or Gitea), or switch on `proxy_download` in GitLab. The same message appears when the server calls itself by another name than your remote's address does (`ROOT_URL` in Forgejo or Gitea, `external_url` in GitLab); use that name in the remote's address.

  A server on your local network needs https.
- **The TeX installer** (the install and update of TeX Live) has no network of its own on Linux and macOS: it downloads with curl through the helper, only from the one mirror that Shale picked. On Windows it keeps its own network: its tools are scripts there, which Shale cannot run in the container.
- **Withdrawn certificates.** The certificate of a server is always checked: who signed it, its name and its dates. Whether it was withdrawn before its time is a separate question, which each system handles its own way. On Linux, curl and git do not ask it. On Windows they refuse a certificate that the system knows as withdrawn; when the system cannot find out, which is usual here because the programs have no network of their own, they connect. For macOS Shale's developers have not tested it.
- **Windows works the same way.** curl and git run in Shale's container on Windows with no network of their own and reach the internet only through the helper, as on Linux and macOS. One thing is missing there still: git over **ssh** has no network on Windows (Git's ssh cannot run in the container), so a remote with an `ssh://` or `git@…:` address fails with a message that says so; use its https address instead (#1257).

# The log of connections

Shale writes one line for every connection it makes for a calendar, a feed account, Paperless, a git server or an add-on, and one for every connection it refuses. *Settings, Data, Connections* shows the log, newest first: the time, who asked (the connection's name, for example `caldav/dav.example:443`, or the add-on and its account), the server and port, whether it was allowed, refused or ended by a limit or an error (with the reason in words), how many bytes were sent and received, and how long it took. The byte counts of a web request are approximate: they count the data of the request and of the answer, not the headers.

- **What it holds:** only the server's name and port. Never the rest of an address (the path and the query), a header, a login, a password or any content of a note, a message or a file.
- **Where it is:** `connections.log` in Shale's data folder on this computer. It is never sent anywhere.
- **How long:** lines older than 30 days are dropped, and the file never grows past 5 MB (the oldest lines go first).
- **Clear** deletes the whole log after a question. This cannot be undone. Shale starts a new log with the next connection.
- The section shows the newest 200 lines and says when there are more in the file.

# In short

| Where | Today | What to do |
|---|---|---|
| Mail and Matrix connections | Hybrid first, X25519 fallback | Nothing |
| CalDAV, downloads, update check | Depends on the system's TLS library | Keep the system up to date (OpenSSL 3.5 or newer) |
| Git sync connection | Depends on OpenSSH (9.0 hybrid, 10.0 ML-KEM) | Update OpenSSH |
| Git login key | Ed25519 | Keep it; replace it with a post-quantum key once your server supports one |
| Mail with GnuPG | Your own keys | Hybrid if the recipients can read it, else Ed25519 with Curve25519, or RSA 4096 (3072 at least); never RSA-2048 |
| Matrix messages in a room | X25519 and Ed25519, no post-quantum yet | Nothing to choose |

See also the [[Glossary]] for the terms.
