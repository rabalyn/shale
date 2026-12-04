### Security

- **Text from other people stays inert in a note**: raw HTML tags in imported mails, chat messages, social posts, calendar entries and Zammad tickets (plain-text articles, the ticket title and the sender name in an article heading) are written as plain text, so they no longer reach notes, exports or a published site. A `<` in normal text, a web address in angle brackets and mail addresses look the same as before (SEC-041).
