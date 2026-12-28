# ADR-0065: One connection broker: Shale alone resolves, checks and opens every connection of a confined program

- **Status**: Accepted (2026-12-04, owner decision on #1042)
- **Date**: 2026-12-04
- **Specs**: SEC-071 to SEC-078 ([`docs/spec/features.md`](../spec/features.md), all SHOULD BE); SEC-067 is reworded
- **Issues**: #1042 (the broker); #994 (part 1 is the core of the broker); #995 (closed, its scope moved into #1042); #1030 (extensions: the other transport); #996 (macOS Local Network, unchanged)
- **Builds on**: [ADR-0055](0055-confinement-at-the-program-chokepoint.md) (confinement), [ADR-0064](0064-network-allowlist-and-socket-relay.md) (allowlist, core-followed redirects, relay), ADR-0056 (add-on API, decisions 3 and 12; Accepted)
- **Supersedes in part**: ADR-0064 section 3 (the relay, SEC-067); sections 1, 2 and 4 stay

## Context

ADR-0064 gives every connector a host list, has the core follow redirects and pin addresses (#994), and plans a socket
relay so a confined program has no network (#995). Worked out program by program, that becomes several ways to make one
connection: curl gets `--resolve`, git gets `-c http.curloptResolve`, ssh gets a `ProxyCommand`, gpg gets the resolver
sockets, extensions get host-opened streams (#1030). Each path has its own resolve, check and pin, so the same rule is
written more than once, and one of the copies is always the one that is wrong.

The owner wants **one way** to make a connection. This ADR makes the relay of ADR-0064 step 3 that one way and says
what the programs and the extensions use to reach it.

## Decision

### 1. One broker; confined programs have no network and no resolver

- A confined program gets **no network permission and no name resolver**. Linux: an empty network namespace. macOS: no
  network rule in the `sandbox-exec` profile. Windows: no network capability for the AppContainer. No resolver files or
  sockets (`/etc/resolv.conf`, `/run/systemd/resolve`, nscd, mDNSResponder) are readable, so `resolver_sockets` and the
  planned `http.curloptResolve` follow-up are dropped.
- **Shale alone** does the rest, in the **broker**: it resolves the name, checks it (the host list and the redirect rules
  of ADR-0064 sections 1 and 2, the local-network rules of #996, the address-class and pinning rules of section 4 below),
  opens the TCP connection and hands the stream to the program. **TLS stays end to end in the program** with the real
  host name; the broker moves ciphertext and never sees a certificate or a password.
- **The core is one piece of code** (`http_redirect.rs` of #994, extended): normalise, check against the grant, resolve
  once, classify, pin, connect. It has **two transports** and no third path:
  1. **A Unix socket in the sandbox** for confined programs (curl, git, ssh), speaking a small SOCKS5 subset.
  2. **The protocol channel for extensions** (section 3).

  In-process clients (the Matrix SDK's checks, IMAP and SMTP in Rust) call the core directly; they need no transport.
- #994's in-process resolve/check/pin is therefore the broker's core, not a per-program path.

### 2. Programs

| Program | How it reaches the broker | Version fact |
|---|---|---|
| `curl` | `--proxy socks5h://localhost/<socket path>`; the broker gets the **host name** (`socks5h`: the broker resolves) and checks it. Redirects stay with the core (`--max-redirs 0`); the core makes the next hop a new run with the new grant, and the broker checks that run's `CONNECT` | curl added SOCKS over a Unix domain socket in **7.84.0** (2022-06; [curl.se/ch/7.84.0](https://curl.se/ch/7.84.0.html): "socks: support unix sockets for socks proxy", PR 8668). `man curl` (`--proxy`, read on curl 8.23.0): "socks5h://localhost/path/to/socket.sock" |
| `git` over https | `http.proxy=socks5h://localhost/<socket path>`; git hands the string to libcurl, so libcurl 7.84.0 or newer is what counts (`git-config(1)`, `http.proxy`: "in addition to the syntax understood by curl") | **To be proven first** in the issue: git parses the proxy string itself for credentials, and whether its path survives to libcurl is not in the manual. If it does not, git over https keeps today's per-port policy as a named, visible exception (support line, SEC-061) until a shim exists. Never a silent fallback |
| `git` over ssh | `ProxyCommand=shale --relay <socket path> %h %p`: a mode of Shale that is a SOCKS5 client of the same socket and splices its standard input and output. ssh still checks the host key against the real name | `ProxyCommand` expands `%h` and `%p` (`ssh_config(5)`). This folds in #995's relay for ssh |
| `gpg` | Confined gpg has **no network**. Shale fetches keys itself (a key server or WKD lookup, through the core) when one is needed. The person's own `dirmngr` (their home) stays as ADR-0055 says | none |
| extensions | the protocol channel (section 3) | none |

The broker speaks only: SOCKS5 version byte, **no authentication** (the endpoint itself is the credential, section 5),
**CONNECT** with a domain name or an IP literal. `BIND` and `UDP ASSOCIATE` are refused.

### 3. Extensions: over the protocol channel, no socket

(The add-on lead session owns this part, #1030; this ADR names the shared core only.) An extension gets **no network and
no socket rights at all**. Two things reach the network for it, both made by the host:

- **A stream: `net/connect`.** It does not take a free host. Its parameters are `{account, kind, host, port}`: it **names
  an account and a stream kind**. The kind is `imap`, `smtp` or `tls`; there is **no raw-TCP kind** (any other kind is
  refused). The host must be in that account's grant, and the kinds that sign in (`imap`, `smtp`) go only to the
  account's **own server** (`grant.is_own`, SEC-070). The host opens the connection and answers `{stream}`; the bytes
  then travel over the extension's existing JSON-RPC pipe: `net/data {stream, data_base64}` both ways (at most 48 KiB per
  chunk), `net/ack {stream, bytes}` for flow control with a 256 KiB window, `net/close {stream}` (`shale-source-protocol`
  `v1/net.rs`, not yet in `dev/integration`; it arrives with `dev/addon-api-810b`). TLS and logins stay in the host.
- **An HTTP request: `http/request`** (EXT-042). It is not a stream: the host makes the request itself
  (`connect::http::request`) and returns the reply (body capped at 512 KiB, URL at 8 KiB). A bigger answer
  is kept in the add-on's spool when both sides list the feature `http-read` (EXT-110, 64 MiB at most) and the add-on reads only
  its own answer with `http/read {handle, offset}` in chunks of at most 512 KiB; without the feature it is an error.

`src/connect/relay.rs` of #1030 is a copy loop over a `Duplex` stream (`connect::stream::Stream` wraps the `Duplex`
trait: `Read + Write + Send + set_read_timeout`, implemented for `TcpStream` and the TLS stream). One thread serves both
directions in turns, because a TLS stream cannot be split. The Unix-socket transport of curl and git reuses that loop by
implementing `Duplex` for `UnixStream`. This also works where the Windows AppContainer refuses loopback, which a socket
might not.

**What exists today and what comes with the core.** Today `stream::open` does only `grant.check(host, port)` by name and
the own-server rule. Resolve once, the check of every address, pinning (section 4, SEC-073), the limits of 5.5 and the
connection log (5.12) are **not there yet**: they arrive with the broker core and apply to both transports (SEC-078).

### 4. Addresses: one set of rules (SEC-073)

- The broker takes a **name or an IP literal** and applies the same list and rules to both. A literal must match an
  entry that is itself that literal; a literal never matches a name entry.
- **Names are normalised** (lower case, IDNA to punycode, one trailing dot removed). A host that looks like a number but
  is not canonical dotted decimal (`2130706433`, `0x7f.1`, `0177.0.0.1`) is **refused**, not interpreted.
- **IPv6 is unwrapped before it is classified:** an IPv4-mapped address (`::ffff:a.b.c.d`), an IPv4-compatible one, NAT64
  (`64:ff9b::/96`) and 6to4 (`2002::/16`) are classified by the IPv4 address inside; the local-use NAT64 prefix
  (`64:ff9b:1::/48`) and Teredo (`2001::/32`) are refused. A **zone id** (`%eth0`) is refused. Refused too: `0.0.0.0`,
  `::`, multicast, and any address whose class does not fit the host (a public name never reaches a loopback, private,
  link-local or shared 100.64/10 address and the reverse, ADR-0064 section 2.2).
- **Resolve once, check every address, connect only to a checked one.** The broker resolves the name once and classifies
  **every** answer; one bad answer refuses the host (none is dropped silently). It connects to a checked address and
  never resolves again for this connection, so a second answer cannot change it (no rebinding). The set of addresses is
  pinned for the redirect hops of the run as in #994.

### 5. Security

1. **Rights per sandbox, no global socket.** One endpoint per sandbox instance, created with **that** sandbox's grant (an
   account's server and the hops the core named for this run; an extension's declared hosts). There is **no** global
   broker socket that any sandbox could ask: that would be a confused deputy that serves whoever reaches it.
2. **How the endpoint reaches the sandbox, and the honest limit.** The best handover is an inherited socketpair end: no
   name in the file system, nothing for another process to find. `curl` and `git` cannot take it: `--proxy` takes a
   **path** (curl has `--unix-socket`, `--abstract-unix-socket` and a proxy path, and no option for a file descriptor;
   `man curl` read), and a path through `/proc/self/fd/N` cannot be connected to. Abstract sockets are not used (no file
   mode; on Linux they are scoped by network namespace only). So:
   - **Decision:** for curl and git the endpoint is a **path socket in a private folder, mode 0700, made for this sandbox
     and allowed only there**, removed with the sandbox. Every `accept` is followed by a **peer check**: Linux
     `SO_PEERCRED`, macOS `LOCAL_PEERPID`, Windows `SIO_AF_UNIX_GETPEERPID` where the system has it. The peer's process
     id must be the sandbox's child or a **descendant** of it (parent chain read from the system, the child held by a
     process descriptor where the system has one, so its id is not reused); anything else is closed at once and logged.
   - **What remains (accepted risk):** a process of the **same user** can reach the 0700 folder, so the peer check is what
     holds; a same-user process that is a descendant, or that wins a race against a dying child, is not told apart.
     Shale does not claim to defend against a process of the same user that is already running as the person.
   - ssh: an inherited descriptor is used **where the program passes it on**. OpenSSH is believed to close descriptors
     above 2 before it runs a `ProxyCommand`, so the first test of the issue decides; if it does, the relay client takes
     the same path endpoint with the same peer check. `ProxyUseFdpass` is no help (it passes a descriptor back to ssh, it
     does not bring one in).
   - **Extensions use no endpoint at all** (the protocol channel), so they have nothing to find.
3. **IP literals:** section 4.
4. **Hostile input and where it is parsed.** The program in the sandbox may be compromised, so its bytes are hostile. The
   broker parses only: CONNECT, a domain of at most 253 bytes (or an IP literal in text form), strict message lengths, no
   second request before the first answer, a handshake time limit; everything else closes the connection. The parser has
   **fuzz tests**. **Where it runs:** parsing in the app process, which holds the secrets (keyring access, tokens in
   memory), is the worse choice. The broker for confined programs is therefore **a separate small process**, a mode of
   the re-exec'd Shale image (`shale --broker`, the trampoline work of ADR-0055; confined itself: no home, no files but
   its own, the network only for the connections it makes) that holds **no keyring access, no token and no account password**: it gets the
   grant on its standard input, takes per-run grants on a control channel, and logs; the only secret it may get is the system proxy's credentials (5.9), handed in on the control channel when a proxy is configured. The host-opened connections of extensions stay in the app
   process, because TLS and logins live there anyway; they use the same core and the same limits, but there is no SOCKS
   parser to attack (the channel is JSON-RPC, parsed by the existing code).
5. **Limits per sandbox:** at most **8 parallel connections**, a connect timeout of 10 s, an idle timeout of 120 s, a
   handshake timeout of 5 s, and a **byte budget** per run (default 2 GiB; a caller that asked for a known large download
   names more). A limit closes the connection and logs the reason. The numbers are proposals. **One model for both
   transports:** an extension gets at most 8 parallel connections (streams; today's `MAX_OPEN_STREAMS` is 16 and is
   lowered to 8 with the core), plus today's 8 requests at once (`MAX_AT_ONCE`) and the flow-control window of section 3,
   with the same timeouts and byte budget.
6. **Fail closed.** If the broker is not there (not started, crashed, a path too long, a refused peer), the program has
   **no network**, never a fallback to its old rules. The endpoint's life is tied to the sandbox: when the program ends,
   the endpoint and its open connections are closed and the folder is removed; a crashed broker takes its sandboxes'
   connections down with it. The named exceptions (git over https in section 2, the Windows fallback in 11) say so in the
   support line.
7. **Domain fronting.** The broker looks at the first bytes of every connection. If they are a **TLS ClientHello** (on
   any port, for example CalDAV on 8443), it reads it (no decryption, at most 16 KiB, 5 s) and requires its **SNI** to
   equal the host that was requested; a missing SNI, a mismatch or an ECH extension (Encrypted Client Hello hides the
   real name; curl does not send one by default) refuses the connection. On port 443 a start that is **not** a
   ClientHello is refused. For plain `http` (this computer only) the first request's **Host header** must name the granted host;
   later requests on the same connection are not parsed (accepted risk: the target is this computer).
8. **Accepted risk: content can still leave for an allowed host.** A compromised program can send what it has read to a
   host on its list. The list limits **where**, not **what**. The DNS side channel, a way out with no list, **goes
   away**, because the program has no resolver.
9. **An upstream system proxy.** If the person's system uses a proxy (`proxy_for`), the broker talks to it, sends the
   `CONNECT` for the checked host itself and **keeps the proxy credentials**; the sandbox sees no `http_proxy`,
   `all_proxy` or similar variable (the clean environment of ADR-0055 keeps none).
10. **ssh:** the `ProxyCommand` runs **inside** the sandbox, so the relay client only talks to the broker endpoint and has
    no network of its own; ssh checks host keys against the real name (`%h`), which the broker never replaces.
11. **The same model on every system.** Linux: empty namespace, the endpoint path allowed (Landlock) in the sandbox.
    macOS: the seatbelt profile allows only that socket path. Windows: the AppContainer gets the socket through an ACL
    for its SID and no network capability. The transport detail differs; the rules do not. Where AF_UNIX (Windows 10
    1803 and newer) or the ACL is missing, **or an AppContainer cannot connect to the socket** (to be proven on a real
    Windows host), that program keeps today's network capability (`internetClient` / `privateNetworkClientServer` by
    `Target`) and the support line (SEC-061) says the broker is missing there: the one fallback, shown, not silent.
12. **A local connection log, with retention.** The broker and the in-process core write one line per connection to a
    **local file** in Shale's data folder (`connections.log`, JSON lines): time, who asked (connector, extension or
    program), host, port, verdict (allowed, or refused with the reason), bytes both ways and duration. **Never**: a URL
    path, a query, a header, a credential, content. It is privacy-sensitive (it shows which servers the person's notes
    reach), so it never leaves the computer, is **kept 30 days and at most 5 MiB** (the oldest lines go first), and
    **Settings → Privacy → Connections** shows it and has **Clear**. The numbers are proposals the owner may change.

### 6. What this costs and what it does not cover

- **A broker thread per connection** (a splice, small) and one broker process (or one shared, with per-sandbox
  endpoints, the issue decides) for the confined programs; a curl run makes one connection per hop, so a redirect chain
  is several `CONNECT`s and several runs.
- **Windows:** AF_UNIX since Windows 10 1803; the socket file gets an ACL for the AppContainer SID; the fallback is 5.11.
  This needs a real Windows host to test.
- **Zammad and CalDAV** go through curl: each hop's grant is the connector's server; a redirect to another host is the
  question of ADR-0064 section 2.5, and the answer extends the grant for the next run. Their name lookup moves out of
  the sandbox, which removes the bug class of a lookup inside it.
- **Not brokered, by design:** the Matrix SDK runs in process and uses the core's checks directly (open point of
  ADR-0064); IMAP and SMTP are in-process Rust (the core opens the stream); the person's own `ssh`, `dirmngr` and
  similar unconfined tools (`program::unconfined`, `UsersOwnTool`) are the person's and use the network as they do.
- **The macOS Local Network prompt** is Shale's, as it already is for curl as a child of Shale (SEC-068, #996).
- **Not a content filter** (5.8) and **not a defence against a same-user process** (5.2).

## Consequences

- **Good:** one place for the host list, the address rules, the pinning and the log; the sandbox shrinks (no network, no
  resolver, no DNS side channel); programs and extensions differ only in the transport.
- **Cost:** a SOCKS5 subset and a broker process to build, fuzz and keep; per-program adapters for three programs;
  Windows proof; the git-over-https question of section 2.
- **Relation to ADR-0064:** section 3 (the relay) is replaced by this broker (SEC-067 reworded); sections 1, 2 and 4 stay
  and #994's code is the broker's core. **#995** is closed in favour of #1042 (its scope, the relay for confined
  programs, is now the broker; its text stays as history).
- **Relation to ADR-0056:** decision 3 (the host opens connections) is the protocol-channel transport of the same core.
- **Spec:** SEC-071 to SEC-078 are SHOULD BE; each flips to IS NOW in the change that makes it true.

## Alternatives considered

- **Per-program pinning** (`curl --resolve`, `git -c http.curloptResolve`): rejected. It is split logic for one thing,
  the program still resolves and connects itself, and the network stays open to the port.
- **A resolver inside the sandbox:** rejected. It keeps the resolver files and sockets readable, is the bug class of the
  Zammad name lookup, and DNS is a channel out with no list.
- **A local TCP proxy** (`127.0.0.1:port`): rejected. Any local program can connect, and macOS shows a firewall prompt.
- **seccomp user notification on `connect()`:** rejected. Check-then-use race on the address in the program's memory.
- **One global broker socket for all sandboxes:** rejected (5.1), a confused deputy.
- **Inherited descriptor only:** best, but curl and git take a path (5.2); used where the program allows it, and for
  extensions the protocol channel.
- **Parsing in the app process:** rejected for confined programs (5.4); kept for the host-opened extension connections,
  where there is no SOCKS parser.

## Open points

- Whether git over https keeps the path of `socks5h://localhost/<path>` (section 2): the first test of the issue.
- Whether OpenSSH passes an inherited descriptor to a `ProxyCommand` (5.2).
- ~~Whether a Windows AppContainer can connect to an AF_UNIX socket with the ACL, and whether `SIO_AF_UNIX_GETPEERPID` is
  there.~~ Answered: yes and yes (amendment of 2026-12-13, Windows proven).
- On Linux the endpoint could be bound inside a mount namespace that only the sandbox sees, which would make the peer
  check a second line of defence; macOS and Windows have no equal, so the model is kept the same.

## Amendments

- **2026-12-12, IMAP IDLE (owner decision N2, #1042).** An `imap` stream of an extension that is in `IDLE` is exempt from
  the idle timeout of 5.5 until the extension sends `DONE`. A liveness check replaces it: such a stream is closed when
  nothing has moved either way for 30 minutes, because RFC 2177 asks a client to re-issue `IDLE` at least every 29
  minutes. The host sees the commands in plain text, since TLS ends in the host (section 3). SEC-078.
- **2026-12-12, order of the work (decided by the orchestrator, owner to confirm).** #1042 is built in two batches. The
  first, `dev/security-1042`, is the core both transports share and the extension side, which the add-on extraction
  builds on: the address rules of section 4 (SEC-073), the connection log (5.12, SEC-077) and the limits of 5.5 with
  the log line on the extension side (SEC-078). The second is the SOCKS endpoint for confined programs, `shale --broker`,
  the sandbox policies without network and the SNI check (SEC-067, SEC-071, SEC-072, SEC-074 to SEC-076). It starts with
  the open points below.
- **2026-12-12, where the log is shown (decided by the orchestrator, owner to confirm).** Shale has no Privacy page in
  its settings, so the connection log is a "Connections" section of Settings → Data, below the servers a connection may
  be sent on to (SEC-065). SEC-077 says so.
- **2026-12-12, spike for the second batch.**
  - curl 8.24 and git 2.56 both carry the unresolved name to a SOCKS5 endpoint on a Unix socket: curl with
    `--proxy socks5h://localhost/<path>` and git with `-c http.proxy=socks5h://localhost/<path>`. git keeps the path, so
    the first open point is answered for git 2.56. Shale checks the git version and refuses the network (fail closed)
    for a git that is older than the oldest version proven to keep the path. The guide names that version.
  - The broker process `shale --broker` (section 5.4) is started per sandbox run. It reads one JSON line on standard
    input: the endpoint folder, the grant, who asked, and the upstream proxy with its credentials if one is configured. It
    binds the endpoint and answers `ready <path>` on standard output. The next line, `peer <pid>`, names the sandbox's
    process, and only that process and its descendants are let in. The end of standard input ends the broker, its
    endpoint and every connection.
  - ssh's `ProxyCommand` is `shale --relay <path> %h %p`: a SOCKS5 client to the endpoint that then copies standard input
    and output. No descriptor is passed, so the second open point does not arise.
  - The broker lives in `src/broker/`, a base module next to `program` and `sandbox`. It splices the two sockets itself (two
    threads; TLS stays in the program, so the stream can be split) and shares the limits of SEC-078 through one base
    module of numbers, not through `connect`.
- **2026-12-12, Windows in the second batch (decided by the orchestrator, owner to confirm).** Whether an AppContainer can
  connect to an AF_UNIX socket with an ACL cannot be proven on this computer. Windows therefore keeps the fallback of
  5.11 (today's network capability by `Target`, and the support line says the broker is missing) until it is proven on
  a real Windows host. Linux and macOS use the broker.
- **2026-12-13, owner decisions on #1042.**
  1. **Git LFS: "Named exception".** A git LFS transfer keeps today's confinement on Linux and macOS: the network by
     `Target` to the remote's host and port, the host pinned by the core. The support line and the guide name it, and
     #1244 moves LFS behind the broker. This replaces the refusal of LFS that the second batch built while the question
     was open.
  2. **Windows: "No network on Windows".** This is not the fallback of 5.11 that the amendment of 2026-12-12 proposed.
     Until a broker exists on Windows (#1250), confined curl and git get **no network** there: a request that needs it
     fails with words that say why, and the support line and the guide say so. The fallback with today's network
     capability is dropped.
  3. **Peer check: "Accept".** The program of a run leads its own process group, and the broker lets in the sandbox's
     process, its descendants by the parent chain, and any process of that group. The confined broker cannot read `/proc`,
     so git's helper processes are found by their group. Only a process of Shale's own session can join the group, and
     Landlock lets the other sandboxes connect to their own endpoint only.
  4. **IMAP IDLE: "Tighten it".** An add-on must not hold a connection open for 30 minutes by writing `IDLE` alone. The
     exemption from the idle timeout starts only when the server answers the add-on's `IDLE` with its continuation
     (`+ …`). It ends with `DONE`, with the server's tagged reply, or with any other byte from the add-on. One IDLE lasts
     at most 30 minutes from the continuation. Every other time, the 120 s idle timeout counts. SEC-078 has the details.
- **2026-12-13, Windows proven on a real host (#1250).** Tried on Windows 11 (build 26300, x64) with curl 8.23.0 of the
  system (Schannel, `UnixSockets`) and Git for Windows 2.56.1, each started in an AppContainer with **no capability**:
  1. **An AppContainer connects to an `AF_UNIX` socket** when the socket file has an entry for the container's SID. The one
     right it needs is `FILE_WRITE_DATA` on the socket file itself; its folder needs no entry (the container may pass
     through folders, `SeChangeNotifyPrivilege`). Without the entry the connection is refused. Without a proxy the same
     program has no network and no resolver ("Could not resolve host").
  2. **`SIO_AF_UNIX_GETPEERPID` is there** and names the process at the other end. For git it is `git-remote-https`, two
     levels below the `git.exe` that was started. **The parents cannot be walked from the broker**, though: at the low
     integrity level a snapshot of the process list (`CreateToolhelp32Snapshot`) shows only the caller, and a low process
     that is not in an AppContainer cannot open a process of an AppContainer at all (access denied, even for
     `PROCESS_QUERY_LIMITED_INFORMATION`, although the access list grants the person and both labels are low). The broker
     can read the member list of a **job object** without opening any of its processes, and every process the program
     starts stays in the job its trampoline puts it in. So the peer check of Windows is membership of the run's job
     (decisions below); Windows has no process groups, and the group rule of decision 3 above is Unix only.
  3. **Both programs take a socket path**, and the name reaches the broker unresolved (`socks5h`). A plain `C:\…` path
     cannot be written: curl and git hand Windows the URL's path with its leading `/` (`/C:/…` is refused), and a path
     without its drive (`/Users/…`) is read against the program's current drive, which is the vault's and may be another
     one. The spelling that works from any drive is the device path `\\?\C:\…`, written with `/\?/` in front: curl
     decodes its URL, so it gets `socks5h://localhost/%5C%3F/C:/…/broker.sock`; git passes the path of `http.proxy` to
     libcurl as it is and strips leading slashes, so it gets `socks5h://localhost/\?/C:/…/broker.sock`. Both reach the
     socket address `/\?/C:/…/broker.sock`, four bytes longer than the path itself, which counts against the 108 bytes
     of `sun_path`.
  4. **No other transport is needed** (no named pipe, no relay): the Unix socket works.
  
  **Decisions (made on #1250, owner to confirm).** The broker of Windows is the same `shale --broker`, started through the
  trampoline. It runs at the **low integrity level**, not in an AppContainer: it must reach this computer and the local
  network, which an AppContainer cannot (loopback), and the low level still keeps it from writing anything of the person's
  but its own folder. The program runs in the AppContainer with no capability; its trampoline gives the container's SID
  the right to the socket file for the run (as any file of the run) and takes it off afterwards. **The peer check is the
  run's job**: Shale draws a secret name for each run (`Local\shale-run-<128 random bits>`) and hands it to the broker in
  its spec and to the trampoline in a variable the trampoline takes out of the program's environment. The trampoline,
  still at the medium level, makes the job under that name and refuses to run when a job of that name is there already;
  the broker opens it with the query right alone and lets in a peer whose process is in its member list. A lower process
  cannot put itself in the job (it cannot write to an object of the medium level), and the program never learns the name.
  The broker needs no `peer <pid>` line on Windows (which has no hook between the fork and the exec to send it from): the
  job is made before the program starts, and a connection from a process outside it is refused. The broker of a run
  ends when the trampoline ends. The fallback of 5.11 and the "no network on Windows" of 2026-12-13 end for https; git
  over **ssh** has no network on Windows still (Git's ssh is an msys program, which an AppContainer cannot start), and git
  **LFS** keeps the named exception as on Linux and macOS.

## Amendment 2026-12-16: what of `/etc` a confined curl and git read (#1246)

Section 1 says no resolver file is readable. `curl` and `git` also read `/etc` whole until now, which holds
`shadow`, `ssl/private` and the host keys. A run of `curl` or `git` now reads only the entries of `/etc` it uses
(the loader's and the clock's files; the certificate stores for TLS; `gitconfig` and `gitattributes`; the system
`ssh_config` and the account files for ssh), the resolver files only for the named exception of a git LFS transfer
(`resolv.conf`, `hosts`, `nsswitch.conf`, `host.conf`, `gai.conf`, `services`). The lists, the rules for links and the
message for a missing certificate store are SEC-101. The broker's own policy is unchanged.
- **2026-12-22, the endpoint path may hold any name (#1575, SEC-103).** Shale refused every endpoint whose path held more
  than ASCII letters, digits and `._-`, so that no consumer needed quoting. A temporary folder below `RUNNER~1` or below a
  user name with a space or an umlaut had no network at all. The path is now quoted per consumer: percent-encoded in the
  proxy URL of curl and git (both decode it once, so the statement of 2026-12-13 that git passes it as it is holds only
  for paths without `%`), and in double quotes in ssh's `ProxyCommand`. On Windows the endpoint's folder name is at most
  five bytes, so that user names up to about 30 bytes fit the 104 bytes of the path.

## Amendment 2026-12-27: git LFS and the TeX installer behind the broker (#1244, #1245)

**Spike, git-lfs 3.8.1 with git 2.56.1.** `git-lfs` is a Go program. With `http.proxy=socks5h://localhost/<socket path>`,
or the same address in `ALL_PROXY` and `HTTP_PROXY`, it drops the path and dials `localhost:1080`: a proxy on a Unix socket
is not possible. With a SOCKS5 proxy on a TCP port of this computer it works, and the names reach the proxy unresolved. The
batch answer of a server may name another host for the files than the server itself (object storage), and `git-lfs`
connects there too.

**Decision for LFS (#1244): Shale makes the transfer, `git-lfs` gets no network.** A relay that listens on a TCP port of
this computer is what SEC-067 and "Alternatives considered" rule out: any local program can connect on macOS and Windows.
Shale therefore speaks the LFS batch API itself through its confined `curl`, which has the broker on all three systems.
`git-lfs` stays for what it does without a network: the filters, the list of the files of a push, the local store and
`file://` remotes. The named exception of 2026-12-13 ends, also on Windows. SEC-105 and SYNC-250 say how.
The media of a published site go by the same transfer, which the Cancel of the publish stops (SITE-065, SITE-069).
Small files of one server go by one `curl` run with one broker (#1728): a run per file cost a new process, broker and
connection each, about 100 times `git-lfs` for 200 small files. The `verify` requests after the uploads go together in the
same way. Each file and each confirmation keeps its own options and its own result.

- The grant is the LFS server (the one of the remote). The hosts of a batch answer are added for the transfer of its files
  only, https only, with the address rules of SEC-073. This allows no more than today's exception does (any host at port
  443), and it is in the connection log.
- What `git-lfs` can do and Shale's transfer does not: a custom transfer agent (`lfs.customtransfer`,
  `lfs.standalonetransferagent`), the pure ssh transfer of git-lfs 3, and resuming inside a file. A repository that needs a
  custom agent gets an error that says so.
- **A redirected download** (decided by the orchestrator, owner to confirm): the `GET` of an object is followed to any
  public `https` host at port 443 without a question. The batch answer can name any public host already, nothing secret goes
  along (no login, no header of the action), and the content is checked by its hash. GitLab with object storage works this
  way, and a background sync must not stop there. Uploads, verify and batch keep the rules of SEC-066. It is a property of
  the grant that only the LFS download sets (`Grant::public_downloads`).
- **What git's configuration says about the server** is honoured where it is safe: the certificate authority and client
  certificate of the person's and the system's configuration (#1034), and every line of
  `http.extraheader`. An authority that is scoped to the server's address is not used for another host, one set for every
  server is.
- **Certificates are always checked** (decided by the owner, 2026-12-27): `http.sslVerify=false` and `GIT_SSL_NO_VERIFY`
  are not honoured. The way for a server with its own certificate is `http.sslCAInfo`.
- **Only the LFS server's own machine may be local** (decided by the owner, 2026-12-27: the machine and not the port): a
  file address on another machine of the local network, or on this computer, is refused. A storage service on the server's
  machine at another port (MinIO next to Forgejo) works: the server's exact host name, https, only addresses that the
  server's name and port resolve to, none of them loopback, for the file itself and a redirect of its download. It gets no
  login, header of the setting or client certificate. A storage on another machine has to be served by the LFS server. A
  server that calls itself by another name than the remote's address does is reached when that name is used in the address.

**Spike, TeX Live 2026.** `install-tl` and `tlmgr` download with perl's LWP, then curl, wget or aria2c. With
`TEXLIVE_DOWNLOAD_PROGRAM` and `TEXLIVE_DOWNLOAD_ARGS` both set, they use that program alone for every file, LWP included.
The arguments are split at spaces, and for a download into a pipe the line goes through a shell, so no argument may hold a
space or a character of the shell. The percent-encoded endpoint of SEC-103 holds none.

**Decision for TeX (#1245): `tlmgr` downloads with curl through the broker**, with the mirror as the only host of the grant
(SEC-106). Shale already picks one mirror before the run. A redirect of a single file is followed: the grant is the boundary,
so one on the mirror's host and port works and one to another server fails. On Windows `tlmgr.bat`
cannot run in an AppContainer: it runs at the low integrity level, which does not close the network, so the broker would keep
nothing from it, and which `curl` TeX Live picks there and how its quoting keeps the endpoint is not tested. Windows stays
as it was: the tools connect themselves. The limit of bytes of a run (2 GiB) is far above an install (about 100 MB
downloaded) and an update of all its packages, and TeX Live downloads one file at a time.
