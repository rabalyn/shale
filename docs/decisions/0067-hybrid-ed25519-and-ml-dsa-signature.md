# ADR-0067: Update files get a second signature, ML-DSA-65, next to the Ed25519 one

- **Status**: Accepted (owner, 2026-12-08, with the recommendations below; nothing is built yet)
- **Date**: 2026-12-08
- **Specs**: UPD-040 ([`docs/spec/updates.md`](../spec/updates.md), SHOULD BE)
- **Issue**: #1037 (this record only; the signing and the check come in later changes, so the issue stays open)
- **Builds on**: [ADR-0037](0037-signed-release-files.md) (the Ed25519 SSHSIG signature), [ADR-0045](0045-matrix-client.md) (`aws-lc-rs` is the one crypto library), [ADR-0023](0023-auto-update.md) (auto-update)

## Context

Every release file carries `<file>.sig`, an SSHSIG signature by the owner's Ed25519 key (ADR-0037, UPD-022).
The public key is in `src/update/release-signing.pub`, so it is in every installed Shale and in the git history.
Shale checks the signature with `aws-lc-rs` (`src/update/sshsig.rs`). The private key lives on the owner's computer
(`~/.ssh/shale_github_signing`; `scripts/sign-release.sh` signs by hand after GitHub has published a release; the
key is never on a runner). The sources do not say how that key is backed up (see "Not verified").

**The threat.** A signature is not a secret that can be recorded and read later. Nobody can forge a signature from
recorded downloads, so this is not "harvest now, decrypt later". It becomes a real danger on the day someone has a
quantum computer big enough to run Shor's algorithm on Curve25519: that person derives the private key from the public
key that is in every install, and can sign a malicious update that every Shale accepts. They would still have to get
the file to the user (a GitHub account, the release page or the network), as any forger must. So this is **not urgent
today**. What makes it worth planning is that **a key built into installed programs is slow to replace**: every
install that does not yet know the new key must first update under the old, breakable key, and some installs never
update. NIST finished its first post-quantum signature standards on 2024-08-13 (FIPS 204 ML-DSA, FIPS 205 SLH-DSA), and
OpenSSH has had a hybrid of its own since 10.4 (see Alternatives).

**What it is not.** It does not help against a stolen private key, a hacked GitHub account that also yields the key, or
a malicious change in the source: those are the same with any algorithm. It does not change the build attestation
(Sigstore), which Shale does not verify itself.

## Decision

1. **Parameter set: ML-DSA-65** (FIPS 204 category 3). Sizes in bytes, from FIPS 204 Table 2; the constants in
   `aws-lc-rs` 1.19.0 (`src/pqdsa.rs`) agree:

   | | public key | private key (full) | signature | category |
   |---|---|---|---|---|
   | ML-DSA-44 | 1312 | 2560 | 2420 | 2 |
   | ML-DSA-65 | 1952 | 4032 | 3309 | 3 |
   | ML-DSA-87 | 2592 | 4896 | 4627 | 5 |

   Size does not matter here: one signature per file (files are up to 400 MB), one key in the program. So take the
   middle set: 44 has the smallest margin (FIPS 204 lowers its claim to category 1 if the random generator has under
   192 bits of strength), and 87 buys nothing for a key used a few times a year. The IETF draft
   `draft-sfluhrer-ssh-mldsa-08` (August 2026) also recommends 65 as the one to implement. The private key can be kept
   as the 32-byte seed (FIPS 204 allows it; `PqdsaKeyPair::from_seed` exists in `aws-lc-rs`).
2. **The second signature sits in a second file.** `<file>.sig` (SSHSIG) stays exactly as it is, so every released
   Shale keeps working. The new signature is `<file>.mldsa.sig`: a text file, first line `shale-mldsa-65-v1`, then the
   raw signature in base64 (3309 bytes, about 4.5 KB as text, under the 16 KiB limit of `MAX_SIG`). A second file is
   simple, leaves the format old versions parse alone, and lets a person check each signature by itself. One new
   combined format would break old versions.
3. **What is signed.** `aws-lc-rs` 1.19.0 documents ML-DSA as "pure" mode with an **empty context string**; a context
   cannot be passed, and HashML-DSA and external-mu are not supported (its own docs say so). So the separation goes
   into the message, not into the context. The message is short and fixed:
   `"shale-release-mldsa-65-v1" 0x00 || len(namespace) as u32 big-endian || namespace || SHA-512(file)`,
   with the same `namespace` as today (`shale-release/<file name>`, so file name, version and system are signed) and
   the same chunked SHA-512 Shale already computes. The prefix means the signature is good for nothing but a Shale
   release file; the namespace, for nothing but that file. The 400 MB file is never held in one buffer for this.
4. **Both must verify; a missing second signature is an error once a version expects it.** The rule lives inside the
   installed program, not in the release, so nobody can strip it from a download:
   - A program that knows the ML-DSA key but is still in phase 1 (item 6) accepts a release without `.mldsa.sig`, but
     a `.mldsa.sig` that is there must be valid, otherwise the update fails.
   - A program in phase 2 has a compiled-in switch "both required": no `.mldsa.sig`, no update (said in words as in
     UPD-023), and a failing second signature is handled like a failing first one (UPD-024). An attacker cannot flip
     the switch, because it is in the program that is already installed. The `.sha256` check stays first.
   - The updater never offers an older release (UPD-030), so an old release without the second file does not return.
5. **The private key.** Made on the owner's computer, never on a runner, by the code that also verifies: a small
   helper built from `aws-lc-rs` (`PqdsaKeyPair::generate(&ML_DSA_65_SIGNING)`, `sign`), called by
   `scripts/sign-release.sh` after the Ed25519 signing and after the same checks (`.sha256`, build attestation). Why
   not a tool that already exists:
   - `ssh-keygen` has no plain ML-DSA-65 key. OpenSSH 10.6 has the hybrid `ssh-mldsa44-ed25519`, but I found no note
     that `ssh-keygen -Y sign` accepts it (see Alternatives).
   - OpenSSL 3.5 has ML-DSA (from memory), but it is a second implementation to install and trust on the owner's
     machine; `aws-lc-rs` is already what Shale ships.

   The key is kept as the 32-byte seed, **encrypted with a passphrase** (`gpg -c` or `age -p`, question 3) next to the
   Ed25519 key. There is no agent for it as for SSH keys, so the helper signs all files of a release in one run and the
   passphrase is typed once. **Backup**: an encrypted copy on a second medium, offline, as for the Ed25519 key.
   **Lost** (no backup): no release can get a second signature; installs in phase 2 refuse every release, those users
   install by hand once, and the spare key (item 6) is the way out only if its private half is kept elsewhere.
   **Leaked**: the same as a leaked Ed25519 key in ADR-0037 (no revocation list; a release with a new key and a note);
   but in phase 2 an attacker with only one of the two keys still cannot make an acceptable file. That is the point of
   "both". The Ed25519 key is untouched by all of this.
6. **Rotation and the order of releases.** A **spare** ML-DSA-65 public key is built in next to the first; its private
   half is made at once and kept offline in a different place, unused until needed; a signature by either counts as
   the ML-DSA signature. Order:
   1. **Release A** (Ed25519 signature only, as today) carries the code: it knows the ML-DSA keys, verifies a
      `.mldsa.sig` when there is one, requires none. Nothing changes for users.
   2. **Releases B, C, ...** carry both signatures. Programs of phase 1 check both; older programs ignore the extra file.
   3. **Release D** switches "both required" on. It is itself signed with both, so a program of phase 1 can take it.
   **A user who skips versions** is not harmed: every release keeps its Ed25519 signature, which a program of any age
   verifies, so any version can jump to the newest release. **A user on a very old version** (before A) makes that one
   jump on the Ed25519 signature alone and is protected by both after it; for that jump the Ed25519 key is still the
   single point, which cannot be improved without a way to reach those installs. **A key change** (either key) is done
   as in ADR-0037 item 3: a release signed by the old key carries the new one; the spare is what makes it possible
   when the main private key is gone. The Ed25519 key has no spare today (question 5).
7. **Is it stable, and on every platform?** In `aws-lc-rs`, ML-DSA left the `unstable` feature in **1.18.0** ("The
   ML-DSA signature APIs are now stable", also with `fips`; released 2026-08-07)
   and is in `aws_lc_rs::signature` in **1.19.0**, the version in our `Cargo.lock` (with `aws-lc-sys` 0.47.0). No
   feature has to be turned on, and the deprecated `unstable::` aliases are not used. The code is in the C library
   (`aws-lc/crypto/fipsmodule/ml_dsa`, with NIST ACVP vectors in the package); I found no per-system `cfg` for it in
   the Rust side, so Linux, macOS and Windows build the same code. I did **not build** it on any of them. The owner's rule
   is that dependencies are mature and maintained: the library qualifies (it already does TLS, mail and the
   signature check, ADR-0045; maintained by AWS; frequent releases), but **its ML-DSA API is new**: stable for about four
   months, and 1.18.0 still changed behaviour (digest verification now always refuses for ML-DSA). Hence the condition below.

## Condition for starting

"Stay on Ed25519 alone until ML-DSA tooling is mature" means: all of these ticked.

- [ ] `aws-lc-rs` has kept ML-DSA stable (no `unstable` feature, none of the types of item 7 removed or renamed) over
      **at least two minor releases and six months** after 1.18.0, so not before about **February 2027**.
- [ ] `cargo audit` shows no open finding for `aws-lc-rs` or `aws-lc-sys` that touches ML-DSA.
- [ ] A test with FIPS 204 / NIST ACVP signature vectors (or a signature made by a second implementation) passes
      in our suite, and `scripts/cross-check.sh` and the macOS and Windows runs pass with it.
- [x] The owner has accepted this record (2026-12-08).
- [ ] The owner has chosen how the seed is encrypted (question 3).
- [ ] The place for the encrypted seed, its backup and the spare key are set up on the owner's machine (item 5).
- [ ] The code of release A (reads `.mldsa.sig`, requires nothing) is written, spec-first, with UPD-040 flipped in parts.

If a quantum computer able to attack Curve25519 is announced before then, the owner decides whether to start
anyway: phase 1 can go out with the library as it is.

## Alternatives considered

- **Doing nothing (Ed25519 alone).** Costs nothing now and there is no attack today. The price is a rotation that
  starts only after the danger exists, over installs that update slowly. Kept until the condition holds.
- **SLH-DSA (FIPS 205, hash-based, final 2024-08-13).** The most conservative assumption (a hash function only), but
  its signatures are many KB long, and `aws-lc-rs` 1.19.0 has no SLH-DSA in its source, so it needs a new dependency to
  vet. Not now; the second-file design could take it later as a third file.
- **LMS and XMSS (SP 800-208, stateful).** One reused state breaks them, and the key is on one person's machine with
  backups, which is where state gets copied. OpenSSH removed its XMSS support in 10.1. No.
- **OpenSSH's own `ssh-mldsa44-ed25519`** (10.4, experimental, key type `mldsa44-ed25519`; 10.6, 2026-10-06, as
  `ssh-mldsa44-ed25519` without the `@openssh.com` suffix, so keys of 10.4 must be remade; 10.6p2, 2026-11-05, allowed
  as a CA algorithm). The same idea by the SSH people, but: its draft (`draft-miller-sshm-mldsa44-ed25519-composite-sigs`)
  is expired and replaced by a working-group draft, so the format may still move; it is ML-DSA-44, not 65; **I found no
  statement that `ssh-keygen -Y sign` supports it**; and an old Shale, which reads `ssh-ed25519` in the SSHSIG file,
  could not read a hybrid in the same file, so a second file is needed in any case. Revisit when OpenSSH documents it
  for SSHSIG and the draft has settled; the second file could then take that format.
- **Sigstore / the build attestation.** Exists (BUILD-014), is keyless, ECDSA, and its trust root is GitHub, which the
  owner's signature is meant not to depend on; Shale would need a Sigstore client. Not post-quantum either.
- **ML-DSA instead of Ed25519.** Breaks every installed version, and trusts a young algorithm in a young
  implementation alone. The hybrid keeps today's assurance and adds the new one.

## Consequences

- Signing a release gets one more file per download and one more secret to keep; the passphrase is still typed once.
- The updater gets a second verification path, one more built-in key (two with the spare) and a switch. No new crate when
  `aws-lc-rs` is used as it is; `Cargo.toml`, `Cargo.lock` and `vendor/` do not change in this record.
- `scripts/sign-release.sh`, the user guide's check by hand (it needs a way to verify the ML-DSA file without the
  program, for example the helper's `verify`) and UPD-022 to UPD-025 change when the work is done.

## Questions to the owner

Answered on 2026-12-08: the owner accepted the recommendations. Question 3 (`gpg -c` or `age -p`) is settled when the key is made.

1. **Accept ML-DSA-65?** Recommendation: yes (44 has less margin, 87 is more than needed).
2. **Accept "wait until the condition is ticked, about February 2027"?** Recommendation: yes; no ML-DSA code before.
3. **How is the seed encrypted: `gpg -c` or `age -p`?** Recommendation: whichever the owner already uses for other
   secrets; an encrypted file next to the Ed25519 key either way.
4. **Sign on the owner's machine only, never on a runner?** Recommendation: yes, as in ADR-0037.
5. **A spare key for both algorithms?** Recommendation: yes, in release A: ML-DSA at once, and a spare Ed25519
   key too, because losing that one after D is the same problem (it needs a new pair and a place for its private half).
6. **How many releases carry the second signature before D?** Recommendation: at least three, so most installs have
   seen a release that knows the key; the owner sets the number.

## Not verified

- **How the Ed25519 key is backed up today.** Code and ADRs name the path and the passphrase only. The owner has to
  say; item 5 assumes an offline encrypted copy.
- **Whether `ssh-keygen -Y sign` supports `ssh-mldsa44-ed25519`.** The OpenSSH notes (to 10.6p2) do not say; the page
  was read only in its first 100 000 of about 740 000 characters.
- **ML-DSA in `aws-lc-sys` on macOS and Windows**: read from the source (no `cfg`; the code is in the C library), not built.
- **NIST's dates for retiring Ed25519 and ECDSA** (NIST IR 8547, final listed as 2026-10-27): not read; none are used above.
- **OpenSSL 3.5 having ML-DSA**: from memory.
- **The IETF drafts** are drafts: `draft-sfluhrer-ssh-mldsa-08` (informational, expires 2027-03-01) and the composite
  drafts of D. Miller (the 00 and 01 versions are expired and replaced by `draft-ietf-sshm-composite-sigs`, not read).
  None of them mentions SSHSIG.

## Sources

- FIPS 204 (final 2024-08-13): <https://csrc.nist.gov/pubs/fips/204/final>, text <https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.204.pdf> (Table 2 sizes, categories 2, 3, 5, the context of up to 255 bytes).
- FIPS 205 (final 2024-08-13): <https://csrc.nist.gov/pubs/fips/205/final>.
- `aws-lc-rs` 1.19.0 source and `README.md` (`src/signature.rs`, "ML_DSA_* Details"; `src/pqdsa.rs`); release notes <https://github.com/aws/aws-lc-rs/releases> (1.18.0, 1.19.0).
- OpenSSH release notes (10.1, 10.4, 10.6, 10.6p2): <https://www.openssh.org/releasenotes.html>.
- IETF drafts: <https://www.ietf.org/archive/id/draft-sfluhrer-ssh-mldsa-08.html>, <https://datatracker.ietf.org/doc/draft-miller-sshm-mldsa44-ed25519-composite-sigs/>, <https://datatracker.ietf.org/doc/draft-miller-sshm-composite-sigs/>.
- NIST IR 8547: <https://csrc.nist.gov/pubs/ir/8547/final>.
