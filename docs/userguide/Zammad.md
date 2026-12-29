---
features:
  - "Zammad: tickets of your helpdesk as notes"
created: 2026-11-29T11:35:43+01:00
---
![[settings-zammad.webp]]

Zammad is an **add-on**: Shale ships it, and you switch it on in **Settings → Add-ons** (see [[Add-ons]]). It runs in a sandbox of its own without any network access: every request to Zammad goes through Shale, which adds your token. If you used Zammad in an earlier version, the first start with this one moves everything over by itself (the accounts, their tokens, the retention settings and what Shale remembered of the syncs) and switches the add-on on; your notes stay where they are.

A ticket of your [Zammad](https://zammad.org) helpdesk becomes a **note** in your vault: its title, its state,
every message (article) as a section, its tags, and the attachments next to it. You can link, search, tag and
write on these notes like on any other, and find out later: "did this come up before?". Shale **only reads**
from Zammad; it never writes to it. Back to [[Start here]]; every setting is in [[Settings reference]].

# Set it up

1. In Zammad, make a **personal access token** (your profile, *Token Access*) with the permission
   `ticket.agent`. A token without it is not refused by Zammad, but a search finds nothing.
2. **Settings → Add-ons → Zammad** (its own page, below Add-ons) **→ Add an account.** Give it a name, the address of your Zammad
   (`https://…`), the token and, if you do not want `Zammad-Tickets`, a folder name below the addons folder of the vault (`addons/` unless you changed it in Settings → Vault). The token goes
   to the system
keyring (never to a file: without a keyring Shale tells you so and does not save it). If your organisation has a user ID that both Zammad and your own contacts carry, name the two
   places: **User ID attribute** here in the account (a custom attribute of the Zammad user, such as `employee_id`), and in
   **Settings → Vault → Address books** the **ID property** of your own address book (a property of your contact notes). The matching
   below tries it first. Leave both empty to match by address and name only.

3. Add at least one **query**. Only tickets that a query finds are synced: there is no "everything I can see".
   A query is written the way you write it in Zammad's search box, for example `tags:vpn`,
   `group.name:"2nd Level" AND state.name:closed` or `owner.login:"me"`. **Add an example** (under the
   list) puts one of the usual ones in for you to edit; press it again for the next one. **Preview** on the row of a query tells how
   many tickets it finds and the first titles, counted the way a sync would count them (with the age limit below).
   It asks in the background, so the window stays usable; a query that Zammad refuses shows Zammad's own words.
   **Only tickets updated in the last (days)** limits the account to recent tickets: a ticket that was last
   changed longer ago is left out, and 0 means no limit. The days are counted back from the time of each sync,
   so an old ticket that gets a new answer comes in again; a note that exists is never removed or changed
   by the limit. If the fetch window in Settings → Data → How long caches are kept is shorter, the shorter
   one counts.
4. **Check the account** (below the list, with a spinner while Shale asks Zammad). It says who the token belongs to, whether it may read tickets and whether
   the search has the index the queries need. A refused token, an address that is not reachable or is no
   Zammad, and a certificate that is not trusted each have their own message. Like **Add an example** and **Preview**, it works before the account is saved: each press asks Zammad
   through a helper that is started just for it, with the address and the token as they stand in the form (a token you typed is held in memory only and
   is not saved by the press). When you edit a saved account, leave the token empty to use the stored one; if you changed the address, type the token
   again: a stored token is never sent to another server. On a new account without a token the answer says that the token is required.
5. **Save.** The computer you saved on becomes the one that syncs this vault (below). The first time the add-on has a note to write into a vault, Shale **asks you** ("Let Zammad write notes into this vault?", naming every folder it would write to, the tickets' folder and the contacts' folder): **Allow** lets it write into exactly those folders, **Not now** holds the notes back until the next start. If you later rename a folder or an update adds a kind of note, Shale asks again for the new folder only. You can take the permission back in Settings → Add-ons.

# What the sync does

- The **first run** of a query fetches all its tickets, in the order of their numbers, with progress
  ("120 of 3400") and **Cancel**. A run that is stopped or fails goes on where it was. A first sync of
  more than 2000 tickets (the limit is a setting) **asks first**, counting only the tickets inside the age limit.
  A query whose search text you **change**, or an account whose age limit you **widen or switch off**, fetches its
  tickets completely once more, with the same question and progress (a ticket that is as its note has it is not
  fetched again). A narrower limit fetches nothing again.
- Later runs fetch **what changed** since the last good run (a day earlier, to be sure): a new article, a
  new state, tag, owner, title, priority, a merge. A ticket that is as the note has it is not fetched again.
  A run that failed on a page or a ticket does not move on, so the next one repeats it: no
  half-finished run counts as done.
- A note that Shale **accepted and could not write at once** (it waits for you to allow its folder, the file was
  being changed all the time, or Shale was closed first) is not forgotten: Shale keeps a short list on this computer
  (ticket numbers only, never a text), and the next run fetches those tickets again, also when nothing changed in
  Zammad, until their notes are written. A ticket that is gone in Zammad leaves the list after a run that went
  through without a failure. If the list is damaged, Shale keeps it beside itself (`.broken-<date>` in the
  vault's `.shale/addon-ledger` folder, or Shale's own folder for a vault in a synced folder) and tells you;
  if it cannot be read at all, Shale takes no Zammad note until you have fixed it.
- It runs **by hand** (Sync now), **at start** and **every hour** by default (off, at start, 1, 3, 6 or 24 hours
  are the choices), as a **background task** with its own entry in the task indicator; two runs of one
  account never overlap.
- **One computer syncs.** The vault names it (Settings → Add-ons → Zammad, "Sync on this computer"; that computer
  needs the token). The others show "Synced on *name*, last at *time*" and never contact Zammad; the notes
  reach them by git sync or the shared folder like any note.
- Nothing is **deleted** unless you switch the optional retention on (Settings → Data → How long caches are kept, the Zammad row, or the row in Data usage): then tickets not updated for N months are moved to the vault's trash or anonymized, only after you said yes there. A file of the ticket that another note, a mail or a person's page also links to is **not** trashed: it moves to `addons/shared/` (named by its hash, with every link to it rewritten and its display text kept), and anonymizing removes only the ticket's own link and the file's name, and tickets older than that are not fetched again. A cleanup that waits for the add-on (a sync or the cleanup of another account is running) reads the setting when it begins: a retention you switched off, or whose yes you took back, in the meantime retires nothing. Otherwise nothing is deleted: a ticket that is gone in Zammad, a query you pause or remove and an account you
  remove leave the notes as they are. Removing an account takes its token out of the keyring (when the settings are saved without the account) and its sync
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
block of its data (sender, from, to, cc, subject, date, attachment names) and its text as Markdown, in a box (a [[Callouts|callout]]) that shows at a glance what you are reading:

| Box | Written as | When |
|---|---|---|
| blue, "From the customer" | `[!zammad-in]` | the customer wrote it |
| green, "To the customer" | `[!zammad-out]` | an agent wrote it and it is not internal |
| orange, "Internal" | `[!zammad-internal]` | an internal note or message |
| grey, "System" | `[!zammad-system]` | Zammad wrote it |

To change a colour or an icon, add a type of the same name under **Settings → Vault → Callout types** ([[Callouts]]). Notes that were imported before have their articles without a box and are left so; an article gets its box when Zammad changes it or the ticket is imported again (delete or move away the note, then sync with a full run). A quote
inside a quote keeps its levels (see [[Notes and links]]), a signature starts with the line `-- `. **Attachments** are in a folder
`<number> <title> files` (named like the note) in `addons/Zammad-Tickets/data/<year>/<month>/` and linked below their article; a picture that was
pasted into the mail stands in the text where it was pasted, and is not listed below again; a file over the limit (25 MB by default)
is not downloaded and the note links back to the ticket; a tiny signature logo that came before is not saved again.
A file is not downloaded a second time while Shale knows that it wrote it for that attachment and the file still holds the
same content. If you changed the file, yours stays as it is and the attachment is saved next to it under a new name (`…-2`);
it is never overwritten.

**Your own text is yours.** Everything below `## My notes`, other properties and your own tags are kept byte
for byte. If you edit what the sync owns (an article's text, the state) and the ticket changes later,
the note is written anew and **your version is kept** as `<name> (my edit <date time>).md` next to it.

# The tickets view

**Zammad Tickets** in the sidebar shows the tickets as one tree (open it with the ticket icon in the ribbon, which is there when you have an account and this vault uses the add-on, see [[Window layout]]): your Zammad **account**, below it the **groups** (a group `Support::Level 1` is the branch `Level 1` below `Support`; tickets without a group are under **No group**, last), below a group the **years** and **months** the tickets were created in (newest first), and in a month the tickets, newest first. Tickets without a readable creation date are under **No date**, last in their group.

- A ticket row shows its title, its state and its **age since it was created**: "today", "3 d", "5 mo" or "2 y" (whole days up to the same day of the next month, then whole months, then whole years). A ticket that is open has a filled dot, a pending one a ring and a closed one a tick, so you do not need the colour to tell them apart; pending and closed tickets are also a little quieter.
- Every branch shows how many of its tickets are open of all of them (`4/31`; hover for "4 open of 31"). Only tickets of the type open count as open; pending, closed and tickets whose state type Shale does not know yet count in the total. Until a sync has written the state type into the notes (the first sync after an update does that for every ticket), the open count can be too low.
- Click a branch, or press Enter, to fold or unfold it. At first the accounts are open and the groups closed; opening a group shows its newest year with that year's newest month open. What you folded or opened stays as you left it, and is remembered in this vault (in `.shale/state.json`, not in the settings, so it does not travel with the vault).
- With the tree selected (click a row, or Tab to it) the keys are Up and Down (the rows in view), Left (close the branch, or go to the branch above) and Right (open the branch, or go to its first ticket), Home and End, and Enter. They only work while the tree has the keyboard, never while you type in the Search titles box.
- Clicking a ticket, or Enter on it, shows it in the **reading pane** beside the tree (below). Up and Down only move the selection; the pane changes when you press Enter or click, as in the mail view. Ctrl+click and a middle click open the ticket's note in a tab of its own and leave the pane as it is. The **Search titles** box narrows the tree by title: the tree is then open along the matches and the counts are those of the matches (see below for the other filters).

## Filtering the tickets

The **Filter** button above the tree opens a menu; what you pick becomes a **chip** under the row, and the tree shows only the tickets that fit. There is no query language.

- **Time**: this year; younger or older than a number of days, months or years; or a range of two days (both days are included; type them as `2026-01-31`). The age is the one shown in the tree, so "younger than 3 months" is what shows "today", days, "1 mo" and "2 mo", and "older than 3 months" is "3 mo" and more. A ticket without a creation date fits none of the time filters.
- **State**: open, pending, closed or unknown, with how many tickets each has.
- **Group**: a group includes the groups below it, and **No group** is a value. In the tree, a right click on a group has **Only this group**.
- **Person** (customer, owner or one of the people of the ticket; the same person is one entry), **Organization**, **Tag** (your Zammad tags, shown without the `zammad/` in front) and **Department**. The department is the customer's: Shale reads it from the contact note that the ticket's customer links to, so a ticket whose customer has no contact note, or none with a department, is under **None**.

A list of values shows what the tickets have, sorted, with a count, and has a search field, so a long list of people stays easy to use. Different filters are combined (open **and** in this group), several values of one filter are alternatives (this person **or** that one). Click a chip to remove it, **Clear all** removes them all. With chips set, the folds of the tree work and are remembered as usual, branches with no matching ticket are not shown and the counts are those of the tickets that are left. When nothing fits, the tree says so and has a **Clear all** button. The ticket that is open in the reading pane stays open when a filter hides it in the tree.

The chips are kept for this vault (and not in its settings, because they can name people), per view; a value that no note has yet stays, so the chips are still there while the notes load. The **Search titles** box is not kept.

# Reading a ticket

![Zammad Tickets: two filter chips above the tree of tickets on the left, the ticket "Label printer prints blank pages" open on the right with its header, its articles and your own notes](z_media/screenshots/zammad-tickets.webp)

The pane shows the ticket you chose without leaving the view, and **nothing in it changes the note**:

- The **title**, then the **header**: the state (with the same mark as in the tree), priority, group, customer, owner, people, organisation and the dates, each under its name; one the ticket does not have is left out. The customer, the owner and the people are links: a click opens that person's note, Ctrl+click or a middle click in a new tab. Times are shown in your time zone.
- The **articles** in the order of the note, each with its heading (who, when, how) and its text as the reading view draws it, with the attachments. A pasted picture, a link or an address is handled as in the reading view: a picture from the web is not loaded unless you allowed that in the settings. A task box in the text does nothing here; edit the note itself for that.
- A part of the note that was edited by hand so that it no longer has the form of an article is shown as plain text with a line that says so. Nothing is hidden.
- **Your own notes** (the part under "My notes") come last, when you wrote something there.
- A ticket with hundreds of articles scrolls smoothly: only the part you see is drawn. A ticket starts at its top; when a sync changes the ticket you are reading, the place you were at stays. If the ticket is gone from the vault the pane says so.
- **Open ticket as note** opens the ticket's note in a tab, where you can edit your own part.
- The panels of the right sidebar (Backlinks, Outgoing links, Outline and the local graph) show the ticket in the pane: the contacts of its header are in Outgoing links. A click opens the note, and Back returns to the view with the same ticket. Nothing there changes the ticket's note.
- **Open in Zammad** opens the ticket in Zammad, in your browser. It is beside Open ticket as note, and in the right-click menu of a ticket in the tree, which has both entries. It is not shown for a ticket that has no usable address.
- Drag the border between the tree and the pane to change the width of the tree; it is remembered. In a window too narrow for both, you see the tree, or the ticket with a **Back** button above it; choosing a ticket shows it again.

# Back to the ticket in Zammad

Every ticket note shows **Open in Zammad** under its title, in the editing view and in the reading view, also when the properties above the text are folded or shown as lines. A click opens the ticket in your browser. Tickets you imported before this was added have it at once: Shale draws the link from the ticket's `zammad-url` property and writes nothing into the note. It is the same address the Properties show, which is a link there too.

- Only a web address (`http://` or `https://`) is opened, as for any link in a note; a ticket whose `zammad-url` is anything else has no link.
- A note that is not a Zammad ticket never has it, and nothing is shown while the Zammad add-on is switched off.
- The same command is **Open the note's item in its source** (Settings → Keybindings, scope Note view, no key by default): with a ticket open it does what the link does, with any other note it says that the note has no address.

# The people: the Zammad contacts

Every person the tickets name (the customer, the owner, the author of an article that Zammad knows) gets **one note** in an
address book of its own, `addons/Zammad-Kontakte/<year>/<month>/<name>.md` (the month the user was created in Zammad). The
first sync adds this book to the address books of the vault (Settings → Vault); the folder name can be changed there, below the
addons folder. The properties are `type: person`, `source: zammad`, `name`, `email`, `emails`, `phone`, `mobile`, `department`,
`organization`, `org-user-id` (only when you named the attribute in the account), `zammad-role` (customer, agent or admin),
`zammad-vip` and `zammad-active`, and `zammad-user-id`, by which Shale
finds the note again: a note you move inside the book folder is still the person's note, is updated where you put it, and is
never moved back. A field Zammad does not give (or the token may not read) is left out.

- The ticket notes show these people as **links**: `customer`, `owner` and `people` point to the contact notes, so a person's
  note lists their tickets as backlinks. The link follows the Zammad user, not the name: two people with one name each get
  their own link. A person Zammad does not know (an address in a mail), a robot and a user the token may not read stay a name in the text.
- **A change in Zammad changes the note** at the next sync (a phone number, a department, a new organisation), also when no
  ticket of that person changed: each sync asks Zammad once for the users changed since the last one. A Zammad that cannot
  answer that is asked about every known contact, at most once a day. A person who was deactivated in Zammad stays, with `zammad-active: false`. Zammad's system user
  and robots (`noreply`, `mailer-daemon` and the like) get no note.
- The sync owns the properties above and rewrites them. **Other properties and everything below the title, `## My notes`
  included, are yours** and stay byte for byte.
- **Your own address book is never written** by the sync: the Zammad contacts are a separate book, so a person can be in both.
  The two are linked, see the next section.
- The contacts are personal data like the tickets: the folder is on the ignore list for git sync and never published unless you
  say so. **The retention covers them:** a retention that deletes or anonymizes old tickets also moves the contact note of a person
  that no younger ticket names to the vault's trash (a note you wrote text in too, so look at the trash first if that matters);
  the names in the anonymized tickets, links included, become pseudonyms.

# Zammad contact or own contact: the same person

A person can be in your own address book (the first one of Settings → Vault → Address books, the people folder) and in Zammad.
After every sync, and again when you change a note of your own address book, Shale looks for the own contact of each Zammad
contact, in this order, the first step that finds anything deciding, upper and lower case ignored:

1. the **organisation's user ID**, when the two places are named (the account's User ID attribute and the ID property of your own address book),
2. **any e-mail address** of the Zammad contact (`email`, `emails`) that is in the own note,
3. the **full name** (the note's file name or its `name` property; `Müller, Hans` is read as `Hans Müller`).

The result is written on the **Zammad** note: `own-contact` is a link to the own note and `own-contact-match` says how it was
found (`id`, `email`, `name`; `manual` when you made the link). **Your own notes are never written.**

- **Not sure is not linked.** An ID or an address that fits more than one own note, and a name that is not unique on both sides
  (two own notes, or two Zammad people, with that name), links nothing: the Zammad note shows a **possible match**, with a
  **Confirm** button for each own note and one **Reject**. Confirm makes the link `manual`; Reject writes `own-contact: none`.
  A link you made or a match you rejected is never changed by a sync (edit the two properties to take it back).
- **You see that the other record exists.** An own contact shows **Also in Zammad:** and a chip per Zammad contact with its
  number of tickets, a Zammad contact shows **Own contact:** with the name and how it was matched. This is in the reading view,
  in the properties card, in the peek, and after the name in the `[[p` person picker. The links and the ticket counts are worked
  out from the notes when you look, nothing about them is stored in your own notes.

# Privacy

Real names and addresses are stored. The folder is on Shale's **ignore list for git sync** and is never
published unless you say so (see [[Git sync]] and [[Publishing a vault]]); a push that would send the folder
is held back until you checked it. The token never appears in a log, and what a run reports holds
ticket numbers and counts, never titles or names. [[Data usage and caches]] lists the tickets of the vault.
