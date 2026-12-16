### Changed

- **CalDAV is an add-on that ships with Shale and is on by default** (#1023): Shale no longer has a CalDAV client of its own; the calendar talks to your server through the add-on `shale-source-caldav`, which sits next to the Shale program in every download (the macOS app, the Linux and Windows archives, the AUR package). You use CalDAV as before; what changed is where you set it up. In Settings → Calendar → Calendars…, **Add a CalDAV account** opens the form of a new account in Settings → Add-ons (what you changed in the dialog is kept), **Find calendars** then lists the calendars of that account to tick, and a calendar of an account has an **Account** button that opens its page, where the address, user name and password are changed once for all of its calendars. CalDAV calendars of an earlier version moved to the add-on by themselves (see the entry about the move).
- **Leaving the calendar settings for an add-on's page no longer loses what you changed**: the list is kept as with **Done** before the page opens.
- **A calendar that cannot be loaded now is still listed in the sidebar**: a calendar whose add-on is switched off or not installed, or an old CalDAV calendar that has not moved yet, has a dimmed row in the Calendar pane with a note and a button that opens the add-on's page.
- **A redirect of a CalDAV server to another address** offers "This is the new address of my server" for the login that the account uses, as it did for the calendar before.

### Removed

- The CalDAV client of the program itself (`calendar::dav`), its keyring code for single calendars and its tests; the test suite `calendar::env_tests` is now `addon_caldav::env_tests` (the add-on, and the calendar store over it, against a real server).

### Internal

- **`shale-source-caldav` is in the checks of every package**: the macOS bundle check lists it with its manifest next to the other add-ons, and the real-server suite builds it first. A run of the whole account (the scheduled run of Settings → Add-ons) answers at once and loads nothing: the calendar store loads each calendar by its own timer.
