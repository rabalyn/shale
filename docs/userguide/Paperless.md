---
features:
  - "Paperless-ngx: the server of a vault"
---
Shale can work with the documents of a [Paperless-ngx](https://docs.paperless-ngx.com) server (version 3.x): find a document while you
type a note, link to it, keep a copy of its PDF in the vault, and put a file of the vault into Paperless. Back to [[Start here]];
every setting is in [[Settings reference]].

**What works today:** setting up the server of a vault and testing the connection. Finding documents while you type, links, copies
and uploads come step by step and will be described here when they arrive.

# Set it up

1. In Paperless, open your user menu, **My Profile**, and copy the **API Auth Token**.
2. **Settings → Paperless.** Type the **address** of the server as you open it in the browser (`https://…`; plain `http` only for a
   server on this computer; no user name or password in it) and paste the **token**. The token goes to the system keyring of this
   computer, never into the vault: another computer asks for it again. Without a keyring Shale keeps it for this run only and tells you.
3. **Other addresses of the same server** (one per line): a link to one of them counts as a Paperless link too, for example the
   address you use at home and the one you use on the road.
4. **Prefix:** one to three letters or digits, `d` by default. Shale will ask the server only after you type `[[d ` and a space in a
   note, so a plain `[[` never sends anything. A prefix that another completion uses (`p`, the people) is refused.
5. **A picked document** says what picking a document will do by default: put a link to it in the note, or download the PDF
   into the vault and link that. A note can choose the other one with the front matter key `paperless: link` or `paperless: download`.
6. **Test connection** asks the server with what you typed, without saving it: it says that the server speaks API version 10, who the
   token belongs to and how many documents it may read. A refused token, an address that is not reachable and a Paperless that is too
   old (before 3.x) each have their own message. **Save** keeps the settings.

# One server per vault

The address, the aliases, the prefix and the choice of a pick are **settings of the vault** (`.shale/settings.json`, [[Vault settings]]): they
travel with it, so every computer that opens the vault knows the server. The token does not. **Remove the server** forgets the settings
and the token of this computer; notes, links and files stay as they are.

A Paperless link is a plain Markdown link, `[Title](https://paperless.example/documents/12/details)`, so it also works in Obsidian and in
the browser.
