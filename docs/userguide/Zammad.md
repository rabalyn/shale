---
features:
  - "Zammad: tickets of your helpdesk as notes"
---
![[settings-zammad.png]]

Zammad is an **add-on**: Shale ships it, and you switch it on in **Settings → Add-ons** (see [[Add-ons]]). It runs in a sandbox of its own without any network access: every request to Zammad goes through Shale, which adds your token. If you used Zammad in an earlier version, the first start with this one moves everything over by itself (the accounts, their tokens, the retention settings and what Shale remembered of the syncs) and switches the add-on on; your notes stay where they are.

A ticket of your [Zammad](https://zammad.org) helpdesk becomes a **note** in your vault: its title, its state,
every message (article) as a section, its tags, and the attachments next to it. You can link, search, tag and
write on these notes like on any other, and find out later: "did this come up before?". Shale **only reads**
from Zammad; it never writes to it. Back to [[Start here]]; every setting is in [[Settings reference]].

# Set it up

1. In Zammad, make a **personal access token** (your profile, *Token Access*) with the permission
   `ticket.agent`. A token without it is not refused by Zammad, but a search finds nothing.
2. **Settings → Add-ons → Zammad → Add an account.** Give it a name, the address of your Zammad
   (`https://…`), the token and, if you do not want `Zammad-Tickets`, a folder name below the addons folder of the vault (`addons/` unless you changed it in Settings → Vault). The token goes
   to the system keyring (never to a file: without a keyring Shale tells you so and does not save it).
3. Add at least one **query**. Only tickets that a query finds are synced: there is no "everything I can see".
   A query is written the way you write it in Zammad's search box, for example `tags:vpn`,
   `group.name:"2nd Level" AND state.name:closed` or `owner.login:"me"`. **Add an example** puts one of
   the usual ones in for you to edit; **Preview** tells how many tickets a query finds and the first five
   titles before you save.
4. **Check the account.** It says who the token belongs to, whether it may read tickets and whether
   the search has the index the queries need. A refused token, an address that is not reachable or is no
   Zammad, and a certificate that is not trusted each have their own message.
5. **Save.** The computer you saved on becomes the one that syncs this vault (below). The first time the add-on has a note to write into a vault, Shale **asks you once** ("Let Zammad write notes into this vault?", with the folders it would write to): **Allow** lets it write there, **Not now** holds the notes back until the next start. You can take the permission back later in Settings → Add-ons.

# What the sync does

- The **first run** of a query fetches all its tickets, in the order of their numbers, with progress
  ("120 of 3400") and **Cancel**. A run that is stopped or fails goes on where it was. A first sync of
  more than 2000 tickets (the limit is a setting) **asks first**.
- Later runs fetch **what changed** since the last good run (a day earlier, to be sure): a new article, a
  new state, tag, owner, title, priority, a merge. A ticket that is as the note has it is not fetched again.
  A run that failed on a page or a ticket does not move on, so the next one repeats it: no
  half-finished run counts as done.
- It runs **by hand** (Sync now), **at start** and **every hour** by default (off, at start, 1, 3, 6 or 24 hours
  are the choices), as a **background task** with its own entry in the task indicator; two runs of one
  account never overlap.
- **One computer syncs.** The vault names it (Settings → Add-ons → Zammad, "Sync on this computer"; that computer
  needs the token). The others show "Synced on *name*, last at *time*" and never contact Zammad; the notes
  reach them by git sync or the shared folder like any note.
- Nothing is **deleted** unless you switch the optional retention on (Settings → Data → How long caches are kept, the Zammad row, or the row in Data usage): then tickets not updated for N months are moved to the vault's trash or anonymized, only after you said yes there. A file of the ticket that another note, a mail or a person's page also links to is **not** trashed: it moves to `addons/shared/` (named by its hash, with every link to it rewritten and its display text kept), and anonymizing removes only the ticket's own link and the file's name, and tickets older than that are not fetched again. Otherwise nothing is deleted: a ticket that is gone in Zammad, a query you pause or remove and an account you
  remove leave the notes as they are. Removing an account takes its token out of the keyring and its sync
  state off this computer, and says so.
- The result of the last run (new, changed, unchanged, files, what the token could not read, errors) is under
  the account. A failed run is also told once in a message.

# The notes

One note per ticket, `addons/Zammad-Tickets/<year>/<month>/<number> <title>.md`, in the month the ticket was **created** in Zammad (it stays there when the ticket changes or gets a new article); the title part of the file name stays as it was
when the note was made, even when the ticket is renamed in Zammad. The properties hold `type: zammad-ticket`,
the number, state, priority, group, owner, customer, organisation, the dates, the queries that found it
and `zammad-id` and `zammad-url`, which Shale uses to find the note again (a note you move inside the folder
is still the note of its ticket, wherever below the folder it is, and is updated where you put it; Shale never moves a note back, and never makes a second one). Zammad's **tags** are in `tags` as `zammad/<tag>`, next to your own.

Below the title every article is a heading (`## 2. Julia Agent, 2026-11-03 09:15, internal note`) with a small
block of its data (sender, from, to, cc, subject, date, attachment names) and its text as Markdown. A quote
inside a quote keeps its levels (see [[Notes and links]]), a signature starts with the line `-- `. **Attachments** are in a folder
`<number> <title> files` (named like the note) in `addons/Zammad-Tickets/data/<year>/<month>/` and linked below their article; a picture that was
pasted into the mail stands in the text where it was pasted, and is not listed below again; a file over the limit (25 MB by default)
is not downloaded and the note links back to the ticket; a tiny signature logo that came before is not saved again.

**Your own text is yours.** Everything below `## My notes`, other properties and your own tags are kept byte
for byte. If you edit what the sync owns (an article's text, the state) and the ticket changes later,
the note is written anew and **your version is kept** as `<name> (my edit <date time>).md` next to it.

# Privacy

Real names and addresses are stored. The folder is on Shale's **ignore list for git sync** and is never
published unless you say so (see [[Git sync]] and [[Publishing a vault]]); a push that would send the folder
is held back until you checked it. The token never appears in a log, and what a run reports holds
ticket numbers and counts, never titles or names. [[Data usage and caches]] lists the tickets of the vault.
