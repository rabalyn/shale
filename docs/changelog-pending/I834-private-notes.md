### Changed

- **A private note is published only by `publish: true` or a ticked type**: e-mails, events, posts, chats, contacts and the notes of the people folder (and Zammad tickets) are no longer chosen by a folder rule or a tag rule, only by their own `publish: true` or when their type is ticked in Settings → Publishing. The page counts the private notes the rules hold back (SITE-056, SITE-058, ZAM-080, ZAM-081, #834).
