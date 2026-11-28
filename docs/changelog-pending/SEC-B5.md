### Fixed

- **Text from other people is inert in notes**: saved posts, archived chat messages and imported mails no longer write live `[[…]]` links, `![[…]]` embeds or `file:` addresses into notes; notes made from a post or a mail carry a `source:` property; names and decoded mail headers lose line breaks and invisible or direction-changing characters; contact notes quote the address; Markdown attachments are saved as files (`name.md.txt`), not as notes; Thunderbird message links read only the profile's mail folders (SEC-041, SEC-042).
