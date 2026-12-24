---
features:
  - "Immich: pictures of your photo library"
created: 2026-12-22T12:00:00+01:00
---
Link to the pictures of your [Immich](https://immich.app) photo library from your notes, save one into your vault, and see what a link stands for without leaving Shale. Back to [[Start here]]; the settings are in [[Settings reference]].

**Immich** is an add-on (see [[Add-ons]]). It **only reads**: it cannot change anything in Immich. It has no network access of its own: every request goes through Shale, which adds your key and only sends it to the server of that account.

# Set it up

1. In Immich, open your account settings and make a new **API key** with only these permissions: `asset.read` (search and cards), `asset.view` (the reduced copies the server makes) and `asset.download` (originals, needed to download). Add `album.read` if the card should name the albums. Do not give it "all".
2. **Settings → Add-ons**: switch **Immich** on, open its page and add an account: a name, the address of your Immich (with the path, if it is served below one, for example `https://intranet.example/immich`) and the key. The address must be `https`. The key goes to the **system keyring**, never to a file.
3. **Search by what is in the picture** is on. It works only if the server has smart search switched on.
4. **Check the account** says which version of Immich answers, which of the permissions the key has, and whether search by content works.

![Settings → Add-ons → Immich: the page of the add-on with one made-up account opened for editing, and the size and location a download starts with](z_media/screenshots/settings-immich.webp)

You can have several accounts, one for each Immich.

# Link to a picture or download it

Type `[[i ` and a part of a file name, of a description or what the picture shows.

**Several words find the pictures that match all of them**, each in another place: the file name, the description, the day taken (`2026-05`), the city, the country or the kind (`video`), for example `lantern meadow`. Immich itself must find at least one of them in the file name or the description, and only the three longest words are asked: a text that is only a city and a year finds nothing. Words in quotes count as one (`"old town"`). A word that you type without its accents (`creme` for `crème`) may be missed. What the smart search finds by what is in the picture is asked with the whole text, need not hold every word, and stands last.

The list shows a small picture, the day taken and the city for each; a video has a small picture too. **Scroll to see every hit**: with the arrow keys, the wheel, your finger or the scroll bar. More are asked from Immich only as you come near the end, one lot at a time, and the last line says when these are all. Picking one writes a normal web link, `[name](https://photos.example/photos/…)`: the description when it is short, else the file name without its ending. It stays a working link without Shale and without the add-on.

**Beside the list** stands the card of the highlighted row (see [[#The card]]), with its small picture. It follows the arrow keys and the pointer as it moves over the rows, and is asked from Immich only when the highlight rests on a row for a moment. In a window too narrow for it beside the list it is left out.

The small pictures are the small copies that your Immich makes. Shale asks for them only once the list has stood still for a moment, so not while you type. They are kept in memory only, never on disk. A key without `asset.view` gives a list and cards with words only.

![A note with "[[i lake" typed at its end and the list below it, turned to Download: each row has a small picture, and each picture says the size and what happens to its location; the card of the highlighted picture stands beside the list](z_media/screenshots/immich-list.webp)

You can also open the list without typing the prefix: **Immich** in the toolbar's **Link** menu, **Link to** in the right-click menu, or the palette command **Insert a link from …** (see [[Editor]] and [[Notes and links]]). The palette command **Insert Picture from Immich (download into the vault)** opens the same list with Download chosen. So does **Picture from Immich** in the toolbar's **Insert** menu and in the right-click **Insert** menu.

![The Insert menu of the formatting toolbar with the entry Picture from Immich](z_media/screenshots/immich-insert.webp)

A row of a picture also offers **Download**, which saves the picture into your vault and links to that file: press its button, or turn the whole list to Download with **Alt+Shift+L** (you can change the key). A video can only be linked.

The first download into a vault asks you once, on this computer. The web link is written at once and becomes the picture when the file has arrived. Undoing a finished download takes two steps of **Ctrl+Z**: the first brings back the web link, the second the text before it.

The file goes into the media folder, named after the original. An existing file is never overwritten, and a picture that the vault already has is stored only once and linked.

A download that arrives incomplete is not saved: the web link stays and you can pick again. Shale knows this from the checksum or the size of the file, when the server says one. Otherwise it reads the file to its end, which it can only do for JPEG, PNG, WebP and GIF, so a HEIC or RAW original with neither is refused too. A picture of an external library that has changed since Immich's last scan is refused until Immich has scanned it again.

The letter **i** is only the default: change it under **Settings → Add-ons → Immich → Prefix after [[**.

# Size and location of a download

On the add-on's page you choose what a download saves, and you can change both for one pick:

- **Size**: the original, or a copy of at most 1024, 2048 (the default) or 4096 pixels on the long side.
- **Location**: **remove** (the default) saves the picture without the place where it was taken; **keep** leaves it in.

While the list stands on Download, **Alt+Shift+S** goes to the next size and **Alt+Shift+G** keeps or removes the location. You can change both keys under **Settings → Keybindings**.

For HEIC, AVIF and RAW files there are limits: the original is saved only with its location. Without the location you get only a smaller picture, as large as the server's preview, or its full-size picture if the administrator of the server switched that on. The other choices are refused with a sentence that says what is possible. Some other files, such as animated pictures or very large ones, have the same limits.

# The card

Resting the pointer on a link to a picture of one of your accounts shows its card. From the keyboard, put the cursor on the link and press **Shift+K** (with vim-style editing), or run **Preview the link at the cursor** from the command palette; **Enter** then opens the link in the browser. The card shows the small picture below its title, then file name, date taken, place in words, camera and lens, exposure, size, albums, people, tags and description, whichever of them there are. The coordinates are never shown, and hidden people are left out. If the card cannot be had, it says whether the picture is gone, the key may not view it or was refused, or the server cannot be reached.

Cards are kept in memory only, never on disk. One that is older than five minutes is shown at once with its time while Shale asks again.

![The card of a link to a picture in Immich: the small picture, the day it was taken, the place and the camera](z_media/screenshots/immich-card.webp)

# What leaves your computer

Only your Immich is asked: the text you type after `[[i `, the small pictures of the rows and cards you see, and the pictures you look at or pick. A picture is saved into your vault only after you pick it. Nothing is indexed: without a connection there are no results and no card.
