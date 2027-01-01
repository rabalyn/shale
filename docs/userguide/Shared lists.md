---
features:
  - "Shared lists"
created: 2026-12-29T18:00:00+01:00
---
Some add-ons offer **shared lists**, such as the shopping lists of a household: today that is [[KitchenOwl]]. Back to [[Start here]]; every setting is in [[Settings reference]].

When the add-on can write (KitchenOwl can), you can **tick off, put back, add and change amounts**. Nothing of this is written into your vault. Deleting an entry for good is not offered.

# Where the lists are

Switch the add-on on in **Settings → Add-ons** and add an account on its page. Then there is

- an **icon in the ribbon** with the name of the add-on,
- the **command palette**: *Shared lists: open …* for a tab, and *Shared lists: … in the sidebar* for a panel of the right sidebar, which shows one list and remembers which one, beside your note.

![[shared-lists-side.webp]]

# The view

![[shared-lists.webp]]

On the left are the accounts (when there is more than one), the groups and their lists. In the middle are the entries of the chosen list by section, with the amount and who added them; what is done stands in a section of its own below. On the right are the details of the chosen entry. The filter narrows the entries by name.

The server is asked only while a list is on the screen, about every 30 seconds, and when you press Refresh. The last state read is kept on this computer only, so it is shown also without a connection, with its time. When the server refuses the token of an account, the view says so and has a button to the account.

# Changing a list

- **Tick off or put back**: `Space`, or click the circle in front of the entry. After ticking off, the keyboard goes to the next open entry, so you can work through a list with `Space` alone.
- **Amount**: `E` opens the amount in the row. `Enter` saves, `Esc` leaves it as it was, an empty field takes the amount away.
- **Add**: `A` goes to the line above the entries. Write the amount before the name (`2 l milk`) or after a comma (`milk, 2 l`). Only a number with a unit (mg, g, kg, ml, l, x) or a bare number counts as an amount; everything else is part of the name. Below the line you see how it is understood. `Enter` adds it.
- **Undo**: `Ctrl+Z` in the list takes back your last change there, also after it was sent, step by step until you close Shale. Inside a text field it undoes your typing.

A change is first kept on this computer and then sent. Without a connection it waits; the entry says so in words ("waiting", "not known", "changed by someone else", "refused") and the head of the list says how many wait. When a change cannot be kept, your text stays in the field with the reason.

`W` opens **Waiting changes**: everything that waits for the account, with the buttons to send again, discard or keep theirs. `Esc` goes back. Removing an account with waiting changes tells you first how many there are.

When somebody else changed the same entry, a question stands below it with both values. You can keep theirs, take yours, or add both amounts when they have the same unit. The question can wait.

# By keyboard

| Keys | Action |
|---|---|
| ↑ ↓ (with Vim-style editing also `j` `k`) | Move |
| Home / End, PageUp / PageDown | First, last, a page |
| ← → | Fold, unfold |
| Ctrl+↑ / Ctrl+↓ | Previous, next section |
| Enter | Open |
| / | Filter |
| Tab / Shift+Tab | Next, previous pane |
| Esc | Back, and out of the view |
| F5 | Refresh |
| o | Open the web page |
| Shift+A | Open the account |
| l | Choose a list |
| Space | Tick off, put back |
| E | Change the amount |
| A | Add an entry |
| Ctrl+Z | Undo your last change of the list |
| W | Waiting changes |

Ctrl is Cmd on macOS. Change them in **Settings → Keybindings**, in the part of the shared lists. The action *Show the shared lists* has no key until you give it one; pressed again it shows the lists of the next add-on.
