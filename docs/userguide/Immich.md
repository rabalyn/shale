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

You can have several accounts, one for each Immich.

# Link to a picture or download it

Type `[[i ` and a part of a file name, of a description or what the picture shows. The list shows the day taken and the city for each. Picking one writes a normal web link, `[name](https://photos.example/photos/…)`: the description when it is short, else the file name without its ending. It stays a working link without Shale and without the add-on. The palette command **Insert Picture from Immich (download into the vault)** opens the same list with Download chosen. So does **Picture from Immich** in the toolbar's **Insert** menu and in the right-click **Insert** menu.

A row of a picture also offers **Download**, which saves the picture into your vault and links to that file: press its button, or turn the whole list to Download with **Alt+Shift+L** (you can change the key). A video can only be linked.

The letter **i** is only the default: change it under **Settings → Add-ons → Immich → Prefix after [[**.

# Size and location of a download

On the add-on's page you choose what a download saves, and you can change both for one pick:

- **Size**: the original, or a copy of at most 1024, 2048 (the default) or 4096 pixels on the long side.
- **Location**: **remove** (the default) saves the picture without the place where it was taken; **keep** leaves it in.

For HEIC and RAW files there are limits: the original is saved only with its location. Without the location you get only a smaller picture, as large as the server's preview, or its full-size picture if the administrator of the server switched that on. Some other files, such as animated pictures, can likewise be saved only as they are.

# The card

Resting the pointer on a link to a picture of one of your accounts shows its card: file name, date taken, place in words, camera and lens, exposure, size, albums, people, tags and description, whichever of them there are. The coordinates are never shown, and hidden people are left out. If the card cannot be had, it says whether the picture is gone, the key may not view it or was refused, or the server cannot be reached.

# What leaves your computer

Only your Immich is asked: the text you type after `[[i `, and the pictures you look at or pick. A picture is downloaded only after you pick it. Nothing is indexed: without a connection there are no results and no card.
