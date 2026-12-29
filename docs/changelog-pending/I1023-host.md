### Added

- **Logins for servers that more than one add-on may use** (#1023, #1237): Settings → Add-ons has a new section, **Logins**. A login is a server address and a user name; its password is kept in the system keyring and never in a file or shown to an add-on. An add-on's account can name a login instead of holding its own address and password, and a login that accounts use cannot be removed until they are.

### Changed

- **Your CalDAV calendars move to the CalDAV add-on on their own** (#1023): when the add-on is installed, each CalDAV calendar of the settings becomes a calendar of the add-on with the same name, colour, place and sync interval, with one login for each server and user name; its password moves into the keyring entry of the login and the old entry is cleared after it is read back. Events, reminders and saved views keep working. A calendar whose password cannot be moved yet stays in the list, says that it waits for the add-on, and is tried again at the next start.
- **A calendar of an add-on that is switched off or not installed stays in the calendar list** with a note and a button that opens the add-on's setup, and loses nothing.

### Internal

- **The calendar store has a backend seam** (#1023): a calendar's events come from a local file or from an add-on behind one interface; the event editor can be opened on an event to fill in and a chosen calendar (for sharing a note as a calendar event).
