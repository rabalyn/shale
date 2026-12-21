# What the feeds stack invents, and how to check it on a real Mastodon server

## What this is for

The test stack for the Feeds view (`tests/feeds-env/`) uses GoToSocial as its Mastodon server. GoToSocial
(version 0.22.6) does not do a few things that Mastodon does. For each of them a small front invents the missing
part, so that the clips of the guide can show the feature. This file lists every such gap, one entry each.

**Nothing in this file was tried on a real Mastodon server.** What is said about GoToSocial comes from its
published API description and its source code, and for every gap below also from the running server (tried on 2026-12-16: it lacks all seven); what is said about Mastodon comes from what Shale expects. Until you
have checked an entry, its status is "not checked", and the clip that uses it shows something nobody has seen on a real server.

## How to fill it in

1. Sign in to Shale with your own Mastodon account: open Feeds, the "⋯" menu, "Accounts…", then "Add an account" with the network Mastodon. If it is there already, use it as it is.
2. Work through an entry's steps. Each step says **only reads** (nothing on the server changes) or
   **posts or changes something** (and then says how to undo it and which visibility to use).
3. Under "Your finding:" write what you saw in plain words, and say if it differs from the expected result.
   Fill in the date and the version of your server (its "About" page names the Mastodon version).
4. Change the status line to "checked: as expected" or "checked: different, see finding".
5. Hand the file back. Whoever reads it changes the stub if a real server does something else.

Posts you make for these checks: use the visibility **Mentioned people only** (nobody is mentioned, so only you can see
the post) and delete the post afterwards (its menu on the server's own page; Shale cannot delete a post). A scheduled post is
cancelled in the "⋯" menu of Feeds, "Scheduled posts…", "Cancel post".

**Opening the feed "Notifications" tells your server that everything shown there was read.** So do `notification-ids` first if
you have unread notifications, and count that small change in for every step that opens this feed.

The entries are in this order: first the ones that only read, then the ones that post or change something.
The same ids are in `tests/feeds-env/gaps.json`; a test keeps the two in step.

## Gaps where you only read

(One exception: opening "Notifications" in `quote-notifications` moves the read marker.)

### `link-cards`

- **Feature in Shale:** a link preview (title and a line of text of the linked page) under a post that contains a link.
- **GoToSocial 0.22.6:** never sends one. Its source says `Card: nil, // TODO: implement cards` (`internal/typeutils/internaltofrontend.go:1338`, tag v0.22.6).
- **What the stub invents:** a preview for the seeded posts that carry a link (a made-up page title and sentence).
- **Clip:** `feeds-tour` (planned: a separate `feeds-link-cards` if the tour gets too long).
- **Check it yourself:**
  1. **Only reads.** Open Feeds, choose your account and the feed "Home".
  2. **Only reads.** Scroll to a post that contains a link to a web page (a news post usually has one).
  3. **Only reads.** Look under the post: is there a box with the page's title and a short text, and a host name?
- **Expected result in Shale:** a card under the post with the title, the description and the host of the page.
- **Status:** not checked
- **Your finding:**
- **Date and Mastodon version of the server:**

### `instance-api-versions`

- **Feature in Shale:** the **Quote** button is under every post. Whether Shale makes a real quote or only puts the post's web address into your text depends on what the server says it can do.
- **GoToSocial 0.22.6:** its server description has no such statement (`internal/api/model/instancev2.go`), so Shale would put the address into the text and say "This server cannot quote posts yet".
- **What the stub invents:** the statement "quotes are known" in the server description.
- **Clip:** `feeds-tour`.
- **Check it yourself:**
  1. **Only reads.** Open Feeds, choose your account, open the feed "Home".
  2. **Only reads.** Press **Quote** under any post. The box opens; nothing is sent.
  3. **Only reads.** Look above the text field for the sentence "This server cannot quote posts yet: the web address of the post is added to your text instead."
  4. **Only reads.** Press **Cancel**.
- **Expected result in Shale:** no such sentence on a server of version 4.5 or newer; the sentence is there on an older one.
- **Status:** not checked
- **Your finding:**
- **Date and Mastodon version of the server:**

### `quote-posts-read`

- **Feature in Shale:** a post that quotes another post shows the quoted post inside a card, with its own counts and buttons (Reply, Boost, Favourite, Quote, Save to vault).
- **GoToSocial 0.22.6:** has no quote posts at all. Its source says "GtS doesn't support quote posts yet" (`internal/typeutils/internaltoas.go:1889`, tag v0.22.6); a post has no `quote` part.
- **What the stub invents:** the quote part on the seeded quoting posts and on posts made through the Quote button (see `quote-posts-write`).
- **Clip:** `feeds-tour`.
- **Check it yourself:**
  1. **Only reads.** Find a post that quotes another post. Quoting needs a server of Mastodon 4.5 or newer: look through your Home feed for a post that shows a framed post inside it. If there is none, ask someone on such a server to quote one of your posts.
  2. **Only reads.** Look at the frame: author, text, and the counts of the quoted post.
  3. **Only reads.** Compare the counts in the frame with the counts of the quoted post itself (open it from its own link): they must be the same.
- **Expected result in Shale:** the frame shows the quoted post with its author, text and its own counts, not the counts of the quoting post.
- **Status:** not checked
- **Your finding:**
- **Date and Mastodon version of the server:**

### `quote-notifications`

- **Feature in Shale:** a row in Notifications: "<name> quoted your post", with the quoting post.
- **GoToSocial 0.22.6:** never sends this kind; its kinds are follow, follow request, mention, boost, favourite, poll, status, sign-up, and edited post (`docs/api/swagger.yaml`, `internal/gtsmodel/notification.go`, tag v0.22.6).
- **What the stub invents:** it renames the "a person you follow posted" notification of a seeded quoting post to the quote kind.
- **Clip:** `feeds-tour`.
- **Check it yourself:**
  1. **Posts or changes something (only the read marker).** Open Feeds, your account, the feed "Notifications".
  2. **Only reads.** If someone has quoted one of your posts, look for a row with a quotation mark and the words "quoted your post". If nobody has, you need a second account that quotes a post of your first one (that is step 1 of `quote-posts-write` with the second account; it posts something).
- **Expected result in Shale:** one row per quote, with a mark "“", the name, and the quoting post below.
- **Status:** not checked
- **Your finding:**
- **Date and Mastodon version of the server:**

## Gaps where you post or change something

### `notification-ids`

- **Feature in Shale:** the dots of unread notifications, and telling the server that you have read them.
- **GoToSocial 0.22.6:** gives every notification an id made of letters and digits (for example `01FC0SKA48HNSVR6YKZCQGS2V8`). Shale reads ids of notifications as numbers (Mastodon's are): it would show no dots and refuse to mark anything as read (`src/social/notifications.rs:278`, `:327`; filed as #1471).
- **What the stub invents:** numbers for the ids of notifications, and the way back to GoToSocial's ids.
- **Clip:** `feeds-tour`.
- **Check it yourself:**
  1. **Posts or changes something (only the read marker of your notifications).** Make sure two or more notifications are unread: ask a friend to favourite two of your posts, or use a second account. Undo: not needed; the marker only moves forward, and the web page of the server shows the same notifications as read.
  2. **Posts or changes something (the read marker).** Open Feeds, your account, the feed "Notifications": the unread ones have a dot. Shale tells the server at once that they were read; the dots stay until the list is loaded again.
  3. **Only reads.** Wait a few seconds, then choose "Reload from the top" in the "⋯" menu: the dots from before are gone.
  4. **Only reads.** Open the server's own web page, Notifications: the same notifications are marked as read there.
- **Expected result in Shale:** dots before, no dots after, and the server agrees.
- **Status:** not checked
- **Your finding:**
- **Date and Mastodon version of the server:**

### `quote-posts-write`

- **Feature in Shale:** the **Quote** button: write a post that quotes another.
- **GoToSocial 0.22.6:** takes no quote field; it would make a plain post without the quote and say nothing.
- **What the stub invents:** it takes the quote field out, lets GoToSocial make the post, remembers the pair and adds the quote part to every later answer for that post.
- **Clip:** `feeds-tour`.
- **Check it yourself:**
  1. **Posts or changes something.** Open Feeds, your account, "Home". Press **Quote** under one of your own **public** posts (not one that only mentioned people can see: Mastodon does not let anybody quote those).
  2. **Posts or changes something.** In the box type "Quote check", choose the visibility **Mentioned people only**, press **Send**, then **Post** in the question.
  3. **Only reads.** Open the feed "Your posts": the new post shows the quoted post in a frame.
  4. **Only reads.** Open the post on the server's web page: it shows the quote there too.
  5. Undo: delete the post "Quote check" on the server's web page.
- **Expected result in Shale:** the new post is posted, and shows the frame at once.
- **Status:** not checked
- **Your finding:**
- **Date and Mastodon version of the server:**

### `retry-key`

- **Feature in Shale:** a post sent twice because the first try seemed to fail is posted once (Shale sends the same key with a retry of the same draft).
- **GoToSocial 0.22.6:** ignores the key (`internal/gtsmodel/scheduledstatus.go:42` says "Currently unused"; `internal/middleware/cors.go:60` only allows the header), so a retry makes a second post.
- **What the stub invents:** it keeps the answer of the first try for an hour and gives it again for the same key.
- **Clip:** planned (`feeds-retry`, only if wanted; it is hard to show).
- **Check it yourself:** this is hard to do with menus, because it needs a send whose answer is lost.
  1. **Posts or changes something.** Open the box, type "Retry check", visibility **Mentioned people only**. Press **Send**, then **Post**, and switch your network off at once (aeroplane mode) so that Shale says the send failed.
  2. **Posts or changes something.** Switch the network on again and press **Post** again (the box stays open with your text after a failure).
  3. **Only reads.** Open "Your posts" and count the posts "Retry check": exactly one means the key works; two means this server does not use the key.
  4. Undo: delete the post or posts on the server's web page.
  If you cannot make the send fail at the right moment, write "not checkable by hand" under your finding.
- **Expected result in Shale:** one post, not two.
- **Status:** not checked
- **Your finding:**
- **Date and Mastodon version of the server:**

## Worth a look: GoToSocial answers, but a real server may do it differently

These are not filled by the stub. If you see something different on your server, write it down under the item. The mark in brackets
says whether the check changes something on your account.

- **Limits** (only reads: open "New post", look, "Cancel")**.** GoToSocial allows 5000 characters, 6 files and 6 poll options; Mastodon usually 500, 4 and 4. Shale reads the limits from the server, so check that the counter in the post box shows your server's own numbers. Your finding:
- **Newer posts of "Your posts"** (posts: write one or two posts for "mentioned people only", delete them afterwards)**.** GoToSocial describes the "newer than" paging of a person's posts as "newer", of the home feed as "immediately newer". Check that "Check now" in "Your posts" finds each new post once. Your finding:
- **Scheduled posts** (posts, undone with "Cancel post")**.** GoToSocial refuses more than 25 a day and 300 in all, and needs at least 5 minutes. Check "Schedule…" with a time 6 minutes ahead (visibility **Mentioned people only**) and that "Scheduled posts…" lists it with the right time; cancel it with "Cancel post". Your finding:
- **Replies in Notifications** (somebody else has to reply; opening the feed moves the read marker)**.** Shale calls a mention of a post that is a reply a "reply". Check one reply to your post. Your finding:
- **Poll ended** (posts a poll; delete it afterwards)**.** GoToSocial polls last at least 5 minutes; check that a poll of yours that ended shows "'s poll has ended" once. Your finding:
- **Pictures** (posts two pictures; delete the post afterwards)**.** GoToSocial answers a picture upload at once and fills in the address later; check that a post with 2 pictures and descriptions arrives with both descriptions. Your finding:
- **Boost and favourite counts** (changes something: use a post of your own, others are notified; press again to undo)**.** Check that the number on the button changes by one after pressing it, and back after pressing again. Your finding:

## Not filled, and why

- `quoted_update` (an edited post that you quoted): needs a real quote first; the stub does not invent it. Shale treats it like an edit.
- Search: Shale does not use the server's search.
