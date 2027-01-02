---
created: 2026-12-29T18:00:00+01:00
---
[KitchenOwl](https://kitchenowl.org) is a shopping list and recipe server that you host yourself. The **KitchenOwl add-on** shows your households and their shopping lists as [[Shared lists]]. Back to [[Start here]] and [[Add-ons]].

**What it can do now:** read the shopping lists, with their sections, amounts, who added an entry and what was bought recently. You can also tick off, put back, add and change amounts; how, is in [[Shared lists]]. It does not delete entries and does not read recipes. Whoever puts a bought thing back on the list is shown as the one who added it; KitchenOwl does that for every app.

# Set it up

1. In KitchenOwl, make a **long-lived token** in the settings and copy it. Shale never asks for your password. This token does not expire and may do everything you may do, so treat it like a password; you can revoke it in KitchenOwl at any time.
2. In Shale, **Settings → Add-ons**: switch **KitchenOwl** on, open its page and add an account: a name, the address of your KitchenOwl (also below a path) and the token. The token goes to the system keyring, never to a file.
3. **Check the account** names the version of the server, whose token it is and your households.

The setting **Pictures beside the entries** switches the small drawings off.

# What stays impossible

This matters when you change a list from Shale.

- KitchenOwl has no write with a condition: between a look and a write lies a moment in which another person's change to the same field can be lost, as between two official apps.
- A tick-off that waits is not applied to a thing that was added to the list again since you saw it: you are asked. After a change of your own to that thing, until the list is read again, only state and amount are compared.
- The official app sends the whole item when any field of it is changed, so it can put an older icon, category or name back.
- Open faults of the official app, not of Shale: changes made offline are lost (TomBursch/kitchenowl#1253, #1338), ticked-off things come back (#1262), a new entry seems missing or is there twice (#1346), mixed fractions add up wrongly (#1312).
