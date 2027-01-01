---
features:
  - "Updates"
created: 2026-11-19T20:05:19+01:00
---
![[settings-updates.webp]]

Settings → **Updates** decides what Shale does when a new release is out on GitHub
(github.com/rabalyn/shale). Back to [[Start here]]; every key is in [[Settings reference]] (`updates`).

# The four choices

Until you choose, Shale looks like **Notify**, and the first time it finds an update it asks.

- **Off**: Shale never asks the network about updates and shows nothing about them. The same
  happens when the environment has `SHALE_UPDATES=off` (for packagers and scripts); Settings says so.
- **Notify**: a notice in the corner says "Shale X.Y.Z is available." with **What's new** (the release
  notes), **Download**, **Install**, **Skip this version** and **Later**. Skip hides that version only;
  the next release is announced again. Later hides the notice until the next check.
- **Download**: Shale downloads the new version in the background and checks it, then the notice
  says it is ready: **Install now**, or **At next start** (the next start installs it by itself).
- **Install**: Shale downloads, checks and installs it, then the notice says "Updated to Shale X.Y.Z."
  with **Restart now**. Restart saves everything the way quitting does, and starts the new version.
  The new version waits up to 20 seconds for the old one to end. If the old one has not ended by
  then (it hangs), a small window says so in plain words: the old Shale still holds your notes, so a
  second one does not start; end it in the task manager or system monitor, or restart the computer, and
  the number of its process when it is known. **Try again** waits again, **Quit** ends. Shale never ends
  the old one by itself and never starts a second one on the same vault.
  **Later** just keeps working: the new version is used the next time you start Shale.

Shale checks a short while after it starts and then every 24 hours; **Check for updates now** in
Settings does not wait and says in words what it found ("You have the latest version, 0.6.6.", the
new version, or why it could not look).

# What is checked, and what is not

Each download of a release has two files next to it. The **`.sha256`** file shows that the download
arrived whole: Shale compares the SHA-256 of what it downloaded with it, and installs nothing when they
differ (the download is deleted and the notice says so). That alone does not show who made the file,
because the checksum comes from the same release as the file; someone who got into the GitHub account
could replace both.

So the owner also **signs** every download with a private key that never leaves his computer, and
the matching public key is built into Shale. The signature is the file `<download>.sig` (an SSH
signature, made with `ssh-keygen -Y sign`; it is tied to that one file name, so the signature of an older
version does not fit a newer one). Shale downloads it, checks it, and installs only a file whose
signature is valid:

- **No signature on the release**: Shale does not download or install it by itself, in any mode. The
  notice says "Shale X.Y.Z is available. It cannot be downloaded from here: … no signature file …" and gives the
  release page, from where you can download it by hand. This is the case for releases from before the signing and for the
  first hours of a new release, because the files are built on GitHub and signed afterwards by the owner. The
  next check (every 24 hours, or **Check for updates now**) offers the installation once the signature is there.
- **A signature that is wrong** (the file was changed, or another key made it): the download is deleted,
  nothing is installed and the notice shows a warning, "… is not signed by the owner of Shale's release key".
  Do not use that file.

To check a download by hand, put the public key into an `allowed_signers` file (`shale ` followed by the
text of the public key, below) and run
`ssh-keygen -Y verify -f allowed_signers -I shale -n shale-release/<file name> -s <file name>.sig < <file name>`.
The public key (also the file `src/update/release-signing.pub` of the repository):

```
ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAb61OywJxPunQYR/F8tjG1h8RjMk5GZWZOJnmDea0uz github signing of rabalyn/shale
```

The release page also has the build attestation, which shows that GitHub's workflow built the file
(`gh attestation verify`).

# How Shale was installed decides what an update does

For now new releases have files for Linux (x86_64) only. On macOS and Windows the notice says that a new version is available
and that the release has no file for this system; nothing is downloaded.

Settings → Updates shows how this copy was installed and, if it cannot update itself, why.

| Installed as | An update |
|---|---|
| Linux, run from the unpacked download | replaces the program and the other files of the folder in place; the old program stays as `shale.old` |
| Linux, `install.sh` (`~/.local`, or a `--prefix`) | runs the new `install.sh` again; the old program stays as `shale.old` next to it |
| Linux, from the package manager (AUR `shale-bin`, `/usr/bin`) | **never touched**: a notice says "Update Shale with your package manager (for example `yay -Syu shale-bin`)" |
| macOS, `Shale.app` | mounts the dmg, puts the new app next to the old one and swaps them, then opens it again. The build is signed ad hoc, so the Keychain may ask for access again |
| Windows, the unpacked zip | renames the running `shale.exe` to `shale.exe.old`, puts the new files in place and starts it again; the next start removes the old file. Shale writes a file `.shale-install` listing the files it put there and replaces only those (and new ones): a `docs` folder or `README.md` of your own next to a bare `shale.exe` is left alone |
| a development build (a `target` folder) | never touched; only a notice |

A folder you cannot write (for example `install.sh --prefix /usr/local` without root) turns Install into
Download: Shale downloads and checks the update and the notice shows the command to run, with
**Copy the command**. For a system-wide prefix the command lets `sudo` unpack the file into a folder that root
makes and run `install.sh` from there, so nothing in your own folders runs as root.

**What's new** shows the release notes from GitHub; they are not signed (only the files to install are), so
treat them as information, not as instructions. After the update, the notes that come with the program itself open
(see above).

# The release notes

After an update Shale opens the **release notes** by itself, in a tab: the notes of the new version and of every
version you skipped on the way, newest first (from 0.8.0 to 0.9.0 you read 0.9.0, 0.8.2 and 0.8.1). They open once
for each new version. Nothing opens on a fresh install, when you go back to an older version, or when the same
version starts again. The tab is read-only, belongs to no vault and is drawn like a note in the reading view, so it
works without a vault open too (then it is the page of the start screen); an issue number such as #123 is a link to
the issue on GitHub.

**Settings → Updates → Open release notes** opens the overview at any time, also with updates set to **Off**:
every version with the day it was released, and a mark for each: the days you ran it on this computer, or
**skipped** for a version between two that you ran. Click a version to read its notes; **All versions** goes back.
The notes are part of the program (the changelog of this build), so they work offline and are as trustworthy as the
program, unlike **What's new** in the notice, which shows the unsigned notes of a release that is not installed yet.

The days come from a small list of the versions that ran here, `installed-versions.json` in Shale's data folder (not
in a vault, so a synced vault does not carry it to another computer). To stop the notes from opening by themselves, untick
**Open the release notes after an update** in the same place (`updates.release_notes`).

# Going back

Where Shale keeps the old program it is `shale.old` next to `shale` (Linux, until the new version has run
for half a minute; then it is removed). To go back before that, close Shale and run
`mv shale.old shale` in the folder. After that, install the older release from its download.

The downloads wait in `<data folder>/shale/updates/<version>/` (on Linux `~/.local/share/shale/updates/`, a folder only you can enter) until they are installed. Before installing, Shale checks the file against the checksum it verified at download time, so a file that changed while it waited is not installed. See also
[[Data usage and caches]].

#userguide #settings
