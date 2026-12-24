---
features:
  - "NetBox: links to the objects of your network"
created: 2026-12-22T12:00:00+01:00
---
Link to the devices, addresses and networks of your [NetBox](https://netbox.dev) from your notes, and see what a link stands for without leaving Shale. Back to [[Start here]]; the settings are in [[Settings reference]].

**NetBox** is an add-on (see [[Add-ons]]). It **only reads**: it cannot change anything in NetBox. It has no network access of its own: every request goes through Shale, which adds your token and only sends it to the server of that account.

# Set it up

1. In NetBox, make an **API token** for a user that may only view. **A token without write permission is enough**: leave "Write enabled" off. The user needs the permission **view** on each type you want to search: devices (`dcim.view_device`), virtual machines (`virtualization.view_virtualmachine`), IP addresses (`ipam.view_ipaddress`), prefixes (`ipam.view_prefix`), VLANs (`ipam.view_vlan`), sites (`dcim.view_site`), locations (`dcim.view_location`) and, if you choose them, racks, circuits, clusters and tenants. Tokens that begin with `nbt_` (NetBox 4.5 and later) and the older kind both work.
2. **Settings → Add-ons**: switch **NetBox** on, open its page and add an account: a name, the address of your NetBox (with the path, if it is served below one, for example `https://intranet.example/netbox`) and the token. The address must be `https`. The token goes to the **system keyring**, never to a file.
3. Choose the **types to search**. Devices, virtual machines, IP addresses, prefixes, VLANs, sites and locations (your rooms) are on; racks, circuits, clusters and tenants are off.
4. Name up to five **Custom fields** to search, if you have some (see [[#Custom fields]]).
5. **Check the account** says which version of NetBox answers and which of the chosen types the token may view. NetBox older than 4.1 works but is not tested.

![Settings → Add-ons → NetBox: the page of the add-on with one made-up account opened for editing, its name, address and token, and the switches for the kinds of objects to search](z_media/screenshots/settings-netbox.webp)

You can have several accounts, one for each NetBox.

# Link to an object

Type `[[n ` and the start of a name, an address or a serial number. The list shows the best matches first, those whose name begins with your text before the rest, eight at a time. **Scroll to see all of them**: with the arrow keys, the wheel, your finger or the scroll bar. More are asked from NetBox only as you come near the end, and the last line says when these are all. A row shows the name, the type, and the status and site (for a location, also the location it lies in, so that two rooms of one name can be told apart; for a VLAN its ID first; for an IP address, the interface and device it is on). Picking one writes a normal web link, `[name](https://netbox.example/dcim/devices/12/)`. It stays a working link without Shale and without the add-on.

**Beside the list** stands the card of the highlighted row (see [[#The card]]), so that you see which object you are about to link. It follows the arrow keys and the pointer as it moves over the rows, and is asked from NetBox only when the highlight rests on a row for a moment. In a window too narrow for it beside the list it is left out.

![A note with "[[n core" typed at its end and the list below it: made-up objects of a NetBox, each with its kind and place, and the card of the highlighted one beside the list](z_media/screenshots/netbox-list.webp)

You can also open the list without typing the prefix: **NetBox** in the toolbar's **Link** menu, **Link to** in the right-click menu, or the palette command **Insert a link from …** (see [[Editor]] and [[Notes and links]]).

The letter **n** is only the default: change it under **Settings → Add-ons → NetBox → Prefix after [[**.

**Several words find what matches all of them**: each one may stand in the name, the type, the status, a field of the card or a tag. NetBox itself must find at least one of them in the object: `switch A1`, where "switch" is only the role and "A1" only the site, finds nothing. `A1 224` finds the room 224 of the site A1, and `switch 224` a switch with 224 in its name. `"floor 1"`, in quotes, counts as one word. A word that is part of a site's name also searches the other words inside that site (not for IP addresses, circuits, tenants or sites themselves). The longest three words are asked from NetBox, and the others only narrow the list; a page can be empty and still offer **More results**, because one page asks NetBox a limited number of times. The limit that remains with comments (and custom fields you did not name), which Shale does not search: two words that both stand only there can be missed, and a fourth or fifth word (or a single letter beside longer words) that stands only there hides the object. Searching by several words was tried with NetBox 4.7 only.

A location is found by its name, slug, facility, description or comments, and by the name of its site only together with another word: `A1 224`, not `A1` alone.

## Custom fields

Under **Custom fields** in the account you name up to five custom fields of your NetBox, by their **name** (not the label), for example `wing`. A word then also finds the objects that hold it in one of these fields, also together with other words: `north 224` finds the room 224 whose `wing` is north. A row that was found by a field, and not by its name, says which: `Wing: north`.

Which values a field can find:

- **Text and URL**: a part of the text.
- **Choice and multiple choice**: with the permission `extras.view_customfieldchoiceset`, the label or the stored value. Without it only the stored value: it finds `g1`, not `Gold grade`.
- **Object and multiple objects** (tenant, rack, site, device and some more): the objects whose name holds the word. This needs the permission `extras.view_customfield`.
- **Whole numbers**: the exact number, written as NetBox writes it (`7`, not `007`). This needs `extras.view_customfield` too.
- **Not searched**: decimals, dates, yes or no, JSON, and a field whose **filter logic** is "Disabled" in NetBox.

Without `extras.view_customfield` Shale tries each field once with a random word, and uses it only if NetBox really filtered. **Check the account** says for each field where it is searched and why not. Custom fields cost further requests, so results may come on a later page: **More results** asks them. The search of custom fields was tried with NetBox 4.7 only.

A type your token may not view is left out of the list. If none can be searched, the list says why, for example that NetBox refused the token.

# The card

Resting the pointer on a link to an object of one of your accounts shows its card. From the keyboard, put the cursor on the link and press **Shift+K** (with vim-style editing), or run **Preview the link at the cursor** from the command palette; **Enter** then opens the link in the browser. The card shows status, role, type and manufacturer, site, location, rack and position, platform, serial number, asset tag, primary addresses, cluster, vCPUs, memory and disk, VRF, VLAN, DNS name, what an address is assigned to, provider, tenant, description, tags and when it was last changed, whichever of them the object has. The card of a location (a room) shows its site, parent location, facility, tenant, description, tags and the number of racks and devices in it. Custom fields that have a value follow the others: at most 20, and 24 fields in all. Comments are not read. If the card cannot be had, it says whether the object is gone, the token may not view it or was refused, or the server cannot be reached.

Cards are kept in memory only, never on disk. One that is older than five minutes is shown at once with its time while Shale asks again.

![The card of a link to a device in NetBox: its status, role, type, site, rack and serial number](z_media/screenshots/netbox-card.webp)

# What leaves your computer

Only your NetBox is asked: the text you type after `[[n ` (several words one by one) and the address of the object whose card you look at. Nothing is stored on disk, and nothing is indexed: without a connection there are no results and no card.
