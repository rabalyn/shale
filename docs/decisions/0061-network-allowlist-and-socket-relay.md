# ADR-0061: Each connector and extension reaches only its hosts: an allowlist in the core, redirects followed by the core, and a socket relay for confined programs

- **Status**: Proposed (2026-12-02; the owner agreed the design in chat, the owner accepts the record separately)
- **Date**: 2026-12-02
- **Specs**: SEC-065, SEC-066, SEC-067, SEC-068 ([`docs/spec/features.md`](../spec/features.md), all SHOULD BE)
- **Issues**: #810 (the epic); the planned work is filed as three issues (#994, #995, #996); related: #868 (the curl HTTP client moves into `src/http_curl.rs`)
- **Builds on**: [ADR-0055](0055-confinement-at-the-program-chokepoint.md) (confinement at the program chokepoint), ADR-0056 (extensions: decisions 3 and 12; still Proposed, on the branch `claude/addon-adr-810`)

## Context

Every external program that talks to a server is confined by ADR-0055: the policy has `network` and `ports`. That limits
a program to a **port**, not to a **host**: Landlock (ABI 4 and newer) only names TCP ports, the macOS `sandbox-exec`
profile allows `remote tcp "*:<port>"`, and the Windows AppContainer has the capabilities `internetClient` and
`privateNetworkClientServer` (chosen from the address class, `sandbox::Target`). Inside that, `curl` follows redirects
itself when `Fetch.follows` is set (`-L`), and the name lookups happen inside the sandbox, so the resolver files and
sockets have to be readable there.

Shale already checks addresses in places: SEC-050 resolves a name that another person gave and pins curl to the checked
address (`netguard::pin`, `--resolve`), SEC-051 follows a CalDAV redirect in the core and refuses a login to another
server, SEC-052 wants an https homeserver. These are checks of single features. There is no rule that says **which hosts a
connector may reach at all**. The connectors (CalDAV, Zammad, Matrix, mail, git, social feeds, link previews) and, with
ADR-0056, third-party extensions each have a short, known list of servers: the ones the person entered, or the ones a
manifest names. A redirect is an answer to the client, so what reaches the other host is only what the core sends in the
next request; a server-side reverse proxy of the configured server is that server's own business and outside this
design. ADR-0056 decision 12 already says "network grants per host" and decision 3 says the host opens the
connections; it does not say how a host is checked or how the sandbox is held to it. This ADR does.

## Decision

The design applies to the built-in connectors and to extensions alike, and to the curl client wherever it lives (today
`calendar/dav.rs` and others; after #868 `src/http_curl.rs`). Two layers, three steps, and a small fourth.

### 1. A host allowlist per connector or extension, enforced in the core (SEC-065)

1. **The list.** A built-in connector's list is the servers in its settings (the CalDAV URL, the Zammad URL, the
   homeserver, the IMAP and SMTP hosts, the git remotes, the instance of a social account). An extension's list is the
   hosts its manifest declares (ADR-0056 EXT-009, capability `network`). The person sees the list at install and
   approves it, and again when an update changes it (like EXT-028 for a wider manifest). The list is data of the core;
   a connector or extension cannot add to it at run time.
2. **The check.** Before every call the core checks the URL or `host:port`:
   - the **scheme** is `https`; plain `http` only for a loopback host (this computer), as today (SEC-052);
   - the **host is normalised**: lower case, IDNA to punycode, one trailing dot removed, an IP literal in its canonical
     form (brackets and zone ids handled);
   - the host is compared **exactly** with the entries. **A subdomain is never implied**: `example.org` does not allow
     `files.example.org`. A pattern `*.example.org` in the list allows any name with at least one label before
     `example.org` (and not `example.org` itself, which has to be listed too); the wildcard stands for whole labels
     only (`*.example.org` is valid, `a*.example.org` is not).
3. **Refusal** names the host and the connector or extension in the message ("`files.example.org` is not on the list of
   the CalDAV connector"), and where the person can change the list (a built-in connector: its settings; an extension:
   the install page).
4. The check is one function in the core that every client uses (the curl client, the mail and git starts), not a copy
   per connector. A call that does not pass it does not happen.

### 2. The core follows redirects, resolves names and pins the address (SEC-066)

1. **No `-L`.** curl runs with `--max-redirs 0`. The core reads a 3xx answer and its `Location`, resolves it against the
   request URL, runs the check of 1 on the new URL and makes the next call. At most **10 hops**; a loop or the eleventh
   hop is an error. A hop from https to http is refused. This generalises SEC-051 (5 hops, CalDAV) to every client and
   the list.
2. **The core resolves the name** and pins the address with `--resolve host:port:address`, as SEC-050 does for another
   person's server. The address class has to fit the host: a public server's name must not resolve to a loopback or
   private address, and a server the person entered as a private address (a homelab) keeps to private ones; this is
   the logic of `sandbox::Target` and `netguard`, one function for both (the Windows AddressKind logic of ADR-0055).
   The class of the pinned address also sets the `Target` of the policy.
3. **Known redirect cases**, which each connector lists in its code and in its spec row, or says it refuses:
   - CalDAV discovery (`.well-known/caldav`, a principal or calendar home on another host): refused today (SEC-051); a
     connector may list the other host, or the person is asked (see 5).
   - Matrix `.well-known` delegation: the homeserver that the delegation names becomes an entry of the list once the
     person confirmed it at sign-in (SEC-052).
   - Sign-in through an identity provider (OAuth): the host does it, in the browser, with its loopback listener
     (ADR-0056 decision 3); the provider's hosts are not on a connector's list, because the connector never calls them.
   - Attachments, avatars and pictures on a CDN domain: listed by the connector (a pattern where the CDN has many names)
     or fetched by the core's own public fetch (SEC-050), not through the connector's list.
4. **Credentials go only to the connector's configured server.** A password, access token, `Authorization` header or
   cookie is sent only to the server the connector is configured for. "Same host" means the same scheme-normalised host
   name and the same port. A redirect on the same host keeps the credentials (an http to https upgrade on the same name
   too, where the check of 1 allows it). A redirect to any other host is followed **without** them, even when that host
   is on the list; only the answer "This is the new address of my server" (5) moves them. A DNS alias (CNAME) is not a
   redirect: the request still names the configured host. This generalises the rule of SEC-051.

   **The method and the body.** A `301`, `302` or `303` follows the usual rule: the next request is a `GET` without the
   body. A `307` or `308` asks the client to send the same method and body again. On the same host the request is sent
   again as it is. To another host, a request **with a body** (`POST`, `PUT`, `PATCH`, …) is **not** sent again: it
   stops with the question of 5, and only "This is the new address of my server" lets it go there (with the body and the
   credentials, as to the new server). "Allow redirects to `<host>`" covers only requests without a body (`GET`, `HEAD`)
   and never sends a body or credentials.
5. **The first redirect to a host that is not on the list asks the person** (decided by the owner). The question names
   the connector, the old host and the new host, and offers:
   - **"Allow redirects to `<host>` for this connector"**: the host is added to the connector's list, stored per
     connector, shown in its settings and removable; the redirect is followed, without credentials (4).
   - **"This is the new address of my server"**: the connector's server setting changes to the new host; from then on the
     credentials go there.
   - **"Refuse"**: the default when nobody answers, for example in a background sync. The sync then fails with a message
     that says what to approve and where.

   For an extension the same question is asked, and the answer extends that extension's approved host list (ADR-0056).

### 3. A socket relay: confined programs run with no network at all (SEC-067)

The allowlist alone does not hold a program that is compromised: the sandbox lets it reach a port on any host. So a
confined program that needs the network gets **no network**, and one **Unix socket per hop** that Shale made.

1. **No network in the sandbox.** Linux: an empty network namespace (already used when `network` is false). macOS: no
   `network-outbound` rule in the profile. Windows: no network capability for the AppContainer. The policy's `ports` and
   `Target` are then not needed for such a program.
2. **One socket per hop.** For each connection the core (a) checked the URL (1), (b) resolved and classified the address
   (2), and (c) made a socket file in a private folder and listens on it. The relay accepts one connection, does the TCP
   connect **to the one checked address and port**, and copies bytes both ways until either side closes; then the socket
   is removed. The program gets the socket as `curl --unix-socket <path> https://host/…`.
3. **TLS stays end to end in the program.** The relay is a splice of bytes and sees only ciphertext. curl still checks the
   certificate against the **host name in the URL**, so a relay that led to a wrong server would fail the handshake. curl
   gets `--noproxy '*'` with `--unix-socket`; a configured proxy is the relay's business (5).
4. **Programs that are not HTTP** (git over ssh, SMTP and IMAP helpers): the same socket is a plain splice to the one
   checked `host:port`. How the program is told to use it (a `ProxyCommand`, a helper, an environment variable) is a
   detail of each program, in its own start code.
5. **A configured proxy.** The relay connects to the proxy (the address that `proxy_for` names, classified and pinned) and
   sends the `CONNECT host:port` for the **checked** host itself. The program never sends a `CONNECT` of its own.
6. **No name lookups in the sandbox.** The program never resolves a name, so the resolver files and sockets
   (`/etc/resolv.conf`, `nsswitch.conf`, the DNS sockets) need not be readable any more, and the policy shrinks by that.
7. **A compromised program reaches only that one host:** it has no network, and the only socket leads to the address the
   core just checked. A second connection needs a second socket, and the core makes it only for a checked hop.
8. **Only socket files, never a localhost TCP listener.** Another program on the computer could connect to a TCP
   listener, and macOS shows a firewall prompt for it. The sockets live in a **private folder, mode 0700**, made for the
   run and removed after it, and only this folder is on the program's allow list.
9. **Path length.** A Unix socket path has at most 104 bytes on macOS and 108 on Linux and Windows. The folder and the
   names are short (a short base such as `$XDG_RUNTIME_DIR` or a short folder of the temp dir, then `s/<n>`); a path that
   would be too long is a **clear error** that names the length and the limit, never a truncated path.
10. **Windows.** AF_UNIX works on Windows 10 (1803) and newer. The socket file needs an ACL that gives the AppContainer's
    SID access (the folder is made for the run and the entry is added with the SID that the run's AppContainer has).
    Where AF_UNIX or the ACL is not available, the program keeps the capability of today (`internetClient` or
    `privateNetworkClientServer` by `Target`) and the support line (SEC-061) says the relay is missing.
11. **It needs the core to know the one checked address per hop**, which step 2 provides. So the order is 1 and 2, then 3.

### 4. macOS Local Network permission (SEC-068)

From macOS 15 a program that connects to a server of the local network (a homelab CalDAV or Zammad) triggers a one-time
permission prompt, attributed to the app. Today that is already true for curl as a child of Shale; with the relay the
connect is done by Shale itself, so the prompt stays with Shale.

1. `scripts/macos-app.sh` writes an `Info.plist` **without** `NSLocalNetworkUsageDescription` today (checked on
   `origin/main`). The bundle gets the key with a plain sentence ("Shale connects to servers on your local network that
   you set up, such as your calendar, ticket or chat server."), and `tests/release_downloads.rs` checks it.
2. A **denied** permission gives a clear message ("macOS has not allowed Shale to reach your local network: Settings →
   Privacy & Security → Local Network"), not a timeout. The core tells a denied permission from an unreachable host as far
   as the system lets it; where it cannot tell, the message for a private address that does not answer names both causes.
3. **Known long-term risks, not caused by this design:** `sandbox-exec` is deprecated (it still works and is what
   ADR-0055 uses on macOS), and App Store sandboxing would rule out `sandbox-exec` altogether (a sandboxed app cannot
   start it). A move to the App Sandbox with a helper per program would replace the profile; the relay (no network in the
   program, one socket) is the part that would carry over.

### Order

(1) and (2) first: small, on all systems, useful alone, and the extension manifests rely on them. (3) next, because it
needs the one checked address per hop from (2). (4) is small and independent. Filed as three issues: #994 (1 and 2), #995 (3,
after #994), #996 (4).

### Why both layers

- The allowlist alone does not stop a compromised program: the sandbox lets it connect to a port, not to a host.
- The relay alone does not stop the core from being tricked into a wrong URL (a redirect, a crafted address, a manifest
  that names too much): it would carry the connection faithfully to the wrong host.

Together, the core decides the one host and the sandbox cannot reach anything else.

## Consequences

- **Good:** one rule for built-in and third-party code; the person sees and approves the hosts of an extension; the
  sandbox no longer needs the resolver and no longer allows a whole port on the whole network; the redirect and pin
  logic that is spread over `dav.rs`, `netguard` and `sandbox::Target` becomes one function.
- **Cost:** a relay thread per hop (small, a splice); each connector lists its redirect cases; a connector with many
  hosts (a CDN, a federated server) needs patterns or the core's public fetch; git over ssh needs a per-program adapter;
  the Windows ACL work needs a real Windows host to test.
- **Behaviour changes to watch:** a self-hosted server that redirects to another name stops working until the name is
  listed (the message says which); a connector that followed `-L` (downloads, the mirror probe) now follows in the core.
- **Relation to ADR-0056:** this ADR is the "network grants per host" of decision 12 and the checks that go with the
  host-opened connections of decision 3. The manifest capability `network` of EXT-009 becomes a list of hosts and
  patterns, not of ports. The older text of EXT-031 on `claude/addon-api-spec-810` ("TCP ports from the manifest") and
  EXT-032 there (a WASI tier with "network access only to hosts their manifest names") read differently from this ADR;
  the newer text on `claude/addon-adr-810` drops both details, so nothing contradicts here once that text is the one
  that lands.
- **Spec:** SEC-065 to SEC-068 are SHOULD BE; each flips to IS NOW in the change that makes it true.

## Alternatives considered

- **seccomp user notification on `connect()`.** The supervisor reads the address from the program's memory, and the
  program (a second thread) can change it between the check and the use: a check-then-use race. Linux only.
- **eBPF cgroup connect hooks.** Exact, but they need root (or `CAP_BPF` and a cgroup the person does not control); Shale
  is a desktop app run by an ordinary user.
- **A proxy that the program must honour** (`https_proxy` pointing at a local proxy). It relies on the program to use it;
  a program that ignores the variable, or opens its own socket, is not held.
- **Restricting DNS only** (a resolver that answers only the listed names). A raw address in a URL, or a library that
  carries its own addresses, is still reachable.
- **A localhost TCP listener for the relay.** Other programs on the computer could connect to it, and macOS asks the
  person about it; socket files in a 0700 folder avoid both.
- **Keep ports only** (today). It limits the port, not the host, and leaves the resolver open inside the sandbox.

## Open points

- The adapter for git over ssh (a `ProxyCommand` through a small helper, or a relay of the ssh transport).
- The Matrix SDK's own HTTP client runs in process, not as a confined program: it gets the checks of 1 and 2 through a
  hook of the connector, not the relay of 3. Whether the SDK allows such a hook is for the issue to find out.
