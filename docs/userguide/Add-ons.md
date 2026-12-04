---
features:
  - "Add-ons"
---
An **add-on** is a separate program that Shale starts to bring something in from outside, such as a helpdesk or a
mail server. It runs next to Shale, shut in a sandbox, and can do only what its entry lists. Settings → **Add-ons**
shows the add-ons that come with this version of Shale, lets you switch each one on or off, and says what is wrong when
one does not run. Back to [[Start here]]; every key is in [[Settings reference]] (`enabled_addons`, `requires`,
`addon_grants`).

This is not the **browser extension** of the [[Web clipper]], which is a part of your browser.

# The list

Each add-on has one entry:

- **The name and version**, with a box that switches it on or off. An add-on is **off** until you turn it on, and an add-on
  that is off never starts.
- **Its state**: *off*; *on, starts when something needs it*; *starting*; *running*; *stopped, starting again* (it stopped
  and Shale is starting it again); *switched off after it kept stopping*; or *not started*.
- **From**: *ships with Shale* (it is a file next to the Shale program and is updated with Shale) or *downloaded*.
  Add-ons ship with Shale for now: the page says so, and nothing is installed or downloaded from here yet. On macOS the
  add-ons are part of the app, and in a Flatpak build they come from Flatpak; the page says which.
- **It may**: what the add-on is allowed to do, such as reach the network, sign in through your browser, start programs or
  notify you. An add-on that comes with Shale shows "not known until it runs" until the list of what it may do is shipped
  with it; it runs with the narrowest sandbox until then.
- **In this vault**: whether the add-on may write notes into the open vault, and where. It says "not asked yet" until an add-on that
  writes notes asks you; your answer is kept with the vault, and **Revoke** takes the permission back.

An add-on starts only when something needs it, and stops again by itself when it has been idle for a while. **Start** (shown
for an add-on that is on and not running) starts it now and asks it to answer; the line **Last start** says whether it did.
**Stop** stops it. Nothing else ever starts an add-on.

# What an add-on that is on shows elsewhere

While an add-on is on, what it brings in shows up in the rest of Shale, whether or not its program is running:

- **Search**: the things the add-on has brought in are found by the search over everything (see [[Search and pickers]]), in a group named like the
  add-on, from the copy Shale keeps on this computer, so they are found offline and while the add-on is stopped. A query that starts with
  the letter the add-on names (if it names one) and a colon looks only there. The button of the group can be switched off like the others.
- **Notifications**: a notification of an add-on comes from its own source, with its own switch and quiet time (the table
  `[notifications.extensions."<add-on>/<name>"]` of the settings file, see [[Notifications]]); an urgent one is not held for the quiet time.
  Shale makes the text of it from its copy of the item: the add-on sends none.
- **Background work**: a long task of an add-on is in the list of running tasks with **Cancel**, which asks the add-on to stop it (see
  [[Background work]]).
- **Data usage**: the caches an add-on reports are rows of Data usage named after the add-on, with a **Clear** that asks the add-on
  (see [[Data usage and caches]]).

Switching an add-on off takes all of this out of the lists at once; your settings for it, its notifications in the list of recent ones
and the record of its caches are kept and are there again when you switch it back on.

# The settings of an add-on

An add-on that has settings of its own shows them below the list, under **Settings of** and its name: a box for a yes or no, a number
in a range, a text or a choice, each with a line that says what it does. A change is saved at once into the settings file, in the table
`[addons.<id>]`, and the settings search finds a field by its name or by the line under it. If an add-on's list of settings is one Shale
cannot show, the page says why and leaves what is written for it in the file as it is; nothing is lost.

# When an add-on keeps stopping

Shale starts an add-on again by itself, waiting a little longer each time. When it has stopped too often in a short time, Shale stops
trying, shows a notice once, and the page shows a banner above the add-on: "… keeps stopping and was switched off. Everything
else keeps working; try again, or check for an update." **Retry** starts it again. Your notes and the rest of Shale are never
held up by an add-on.

If your system cannot shut the add-on in a sandbox, Shale **does not start it** and the banner says why. It never runs an add-on
without the sandbox.

# A vault that needs an add-on

A vault remembers which add-ons it uses (`requires` in `.shale/settings.json`, which travels with the vault, see [[Vault settings]]), so
a second computer can offer them. When you open a vault that needs an add-on that is switched off, or that this version of Shale does
not have, Shale says so once, and the section **Needed by this vault** of Settings → Add-ons has the note: **Enable** switches on an add-on
that is there, and for one that is not, the note says why it cannot be installed. Nothing is installed or switched on without your click,
and the notes of the vault stay plain Markdown files whatever happens.
