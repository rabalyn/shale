---
features:
  - "Forges: issues, pull requests, commits and CI of your forge accounts"
created: 2026-12-15T18:00:00+01:00
---
Read the issues, pull requests, commits and CI runs of your code forges next to your notes. **Forges** works with GitHub, Gitea, Forgejo, Codeberg (which is a Forgejo) and GitLab. Back to [[Start here]]; every setting is in [[Settings reference]].

**Shale reads, and writes only when you turn it on for an account and press Send.** You can look at everything a token may see, open an item in your browser and copy its link. Writing (a comment, a new issue or pull request, closing and reopening, labels, reactions) is **off for every account** until you switch on **May write** in its settings; see "Writing" below. Making a note per item (**Follow**) is not there yet; the button is hidden until it is.

Forges is an **add-on** (see [[Add-ons]]). It runs in a sandbox of its own without any network access: every request to your forge goes through Shale, which adds your token, and only Shale sends requests. Without the add-on, or while it is switched off, the Forges section of the sidebar and the Forges tab say so and have a button to the add-on's page.

# Set it up

1. In your forge, make a **personal access token** with the fewest rights that work. To only read, that means **read only**: on GitHub a fine-grained token with *Issues*, *Pull requests*, *Contents* and *Actions* set to read; on GitLab the scope `read_api`; on Gitea and Forgejo `read:issue` and `read:repository`. A token that can read only cannot change anything on the forge, whatever you set in Shale. To write as well, the token needs the right to write issues and pull requests (on GitHub *Issues* and *Pull requests* set to write; on GitLab `api`; on Gitea and Forgejo `write:issue` and `write:repository`), and you also turn on **May write** (below).
2. **Settings → Add-ons**: switch **Forges** on, then open its page and choose **Add an account.** Give it a name and the address of the forge (`https://github.com`, `https://codeberg.org`, or the address of your own Gitea, Forgejo or GitLab), the **kind of forge** (`github`, `gitea`, `forgejo` or `gitlab`) and the token. The token goes to the **system keyring**, never to a file: without a keyring Shale tells you so and does not save it.
3. Under **Repositories to follow** list the repositories you want, as `owner/name` (on GitLab `group/project`). Without any, the repositories the token can see are offered.
4. **Check the account** says who the token belongs to and what it reaches. A refused token, an address that cannot be reached and a certificate that is not trusted each have their own message.

5. **May write** is a switch of the account, **off by default**. With it off, the account has no comment box, no close or reopen button, no labels button, no new-issue button and no reaction buttons (the numbers of reactions are shown as words), and Shale refuses to send a write for it even if something asked it to. Turn it on only for an account whose token you want Shale to write with.

The account form has no setting for how often Shale looks for changes: a list is asked for again when you open or refresh it, not by a timer.

# The Forges section

The **Forges** icon in the ribbon (a forking line) comes once the first account exists; a person who takes it off the ribbon does not get it back by itself. The section lists your accounts with the kind of forge in words, and a red dot when the latest run in Actions of a followed repository failed (the first run of the repository's Actions list). Under an account are the followed repositories, each with **Issues**, **Pull requests**, **Commits** and **Actions**, and the word "failed" at Actions when the latest run failed. Beside Issues and Pull requests is the number of open ones. Gitea and Forgejo report both with the repository. GitHub and GitLab do not, so Shale asks them for the open pull requests of each followed repository after the list has been shown (the numbers appear a moment later, and GitHub's number of issues is its count less the pull requests, which it includes). A number Shale could not get, because the forge refused or did not say, is left out, not shown as 0; a real 0 is shown. **All repos…** opens a picker over every repository of the account. A click opens the list in a tab; Shift+click or a middle click opens a tab of its own.

# The list

- Filter chips: **Open / Closed / All**, **Mine**, **Assigned**, **Review requested** (pull requests) and **Label**.
- The filter box narrows the page you see at once; Enter asks the forge to search for the text.
- A row shows the state as an icon **and** a word, the number, the title, labels, the author, how long ago and the number of comments. A run in Actions also has a CI chip with its state in words. The commits list shows the short id and the subject; Actions shows the workflow, the branch and what started the run.
- `j` and `k` move, Enter opens the item, `n` and `p` turn the page, `/` goes to the filter box. **Review requested** is on the pull request lists; GitLab has no such filter, so on a GitLab account the chip has no effect. The footer says how many items are shown, when the list was updated and, when it is older than it should be, that it is refreshing.

# The detail

Choosing an item shows it in a split on the right, or in the place of the list in a narrow window, with a **Back** button.

- The title, the state, labels, the people it is assigned to and the milestone. For a pull request its branch. The CI result of a pull request, an issue or a commit is not shown yet: the views do not ask the forge for the checks of a commit. CI shows for the runs in **Actions**: a row has the state of the run in words, and opening a run shows it as one **CI** chip with that state (no chip per job yet), which opens the run in your browser.
- The text of the item and then its **comments**, thirty at a time: **More comments** loads the next ones.
- **Open in browser**, **Copy link** and **Copy as Markdown link**.

Everything a forge sends is treated as **untrusted text**. Control characters and characters that turn text around are taken out of titles and names. A text is shown as plain text: `[[links]]` and `![[embeds]]` of your vault stay words, raw HTML is not drawn, and a link opens only if it is a web address; while the pointer is on a link, Shale says which host it really goes to, whatever the link's own words say, and says so when it will not open the address. `@name` and `#12` stay plain text. A picture that stands alone on a line follows the setting for pictures from the web (off by default): you see a box that says where the picture would come from, and a click loads that one; with the setting on, it loads when shown. Any other picture is only a link.

# Writing

For an account with **May write** on, the detail of an issue or pull request has a **comment box** under the comments, **Close** or **Reopen**, **Labels…** and the reactions; the footer of a list has **New issue** (or **New pull request**). Nothing is sent by a key, and nothing is sent until you press a button that says what it does.

- **A text** (a comment, an issue, a pull request) is written in Markdown. **Preview** shows who sends it (the account and the host of the forge), where it goes (`owner/name#12`) and the text as it will be sent, drawn like any text of a forge; **The exact text** under it shows the characters themselves. **Send** is only in the preview, and what is sent is exactly what the preview showed. If you change the text, the preview closes and you preview again. If the text looks like a password or a token, the preview says so and **Send anyway** needs a second click.
- **Close and reopen** ask one line, such as "Close owner/name#12?", with **Confirm** and **Cancel**. **Labels…** asks the forge for the item again and shows its labels as buttons: press one to take it away, press a label of the repository to add it, or type a name of your own (it may hold a comma) and press **Add**. **Review** then says what is **added**, what is **taken away** and what the labels will be, and **Confirm** sends exactly that, made again from the newest labels Shale has; if they changed meanwhile, you see the new line and nothing is sent until you confirm again. An item with more labels than one change can carry says so and cannot be edited here. A label that somebody adds between the last refresh and your confirm can still be lost, because the forge takes the whole list. A **reaction** is sent by clicking it (clicking one that is yours takes it back); the **＋** menu adds another.
- **What comes back.** When the forge took it, Shale shows what the forge returned (your comment at the end of the timeline, the item as it is now; on a long thread it stays where it is until the page that has it is loaded) and asks the forge again for the item and its lists. When the forge **refused** it, nothing was changed, your text stays in the box and the forge's words are shown. When Shale **cannot tell whether it arrived** (the connection broke after the request left, the forge answered with a server error, the add-on stopped, Shale ended), the box says "It is not known whether this arrived", **Send is switched off**, and the text stays. **Check on the forge** looks for it (reading only, by your own login): if it is there, you can **clear the draft** or **send again**; if it is not there, you can send again through the preview; if the check failed, it is still not known. Shale never sends a write twice by itself and never clears your text by itself after that.
- **Unsent texts are kept** so that you do not lose them: closing the preview, the item or the tab, a refusal and quitting Shale all keep what you wrote, and it is there again when you open the same item. They are saved in a file of Shale's own folder on this computer (`forge-drafts/drafts.json` in the data folder, for example `~/.local/share/shale/` on Linux), **not encrypted**, readable by your user account only, never in a vault, never synced and never in an export. A draft is removed when its text is sent, or when you press **Discard the text**, or when you remove the account (Shale tells you how many drafts it has before it does: the first press of **Remove** only tells, the next one removes). A saved text that cannot be read locks its box (with **Try again**) instead of being written over. After **Check on the forge** found nothing and you sent again, a second check still looks back to your first press. If the unsent texts of a removed account cannot be removed, Shale tells you which file they are in and tries again. Shale saves the draft **before** it sends: if it cannot (the disk is full, the file is not writable), it does not send and says why; if the open vault would contain that folder, drafts cannot be kept and sending is off. At most 60 drafts or 2 MiB are kept; when that is full, the new text is not saved and Shale says so, but no older draft is dropped. A file that cannot be read is set aside as `drafts.json.broken-…` and you are told. While a write is on its way or not known, its text box is read-only.

# The command palette

With a forge account, the command palette (Ctrl+Shift+P) has three commands. **Forge: open issue…** asks for one of your followed repositories and then the number of the issue (`12` or `#12`) and opens it with its detail. **Forge: open repo…** asks for one of your followed repositories, or any other repository of the account, and opens its issues. **Forge: refresh** asks the forge again for the list in the tab you are looking at, and for the item open in it.

The views never make you wait: while an answer is on its way you see "Loading…", and when the add-on is not running you see that, with what was loaded before.

# Privacy

Shale sends requests to the forges you added and to nobody else, and writes only for an account with **May write** on, after you pressed Send or Confirm. Unsent texts are kept on this computer as described under "Writing". The token is kept in the system keyring and is never written into the settings file, a note, a log or a message of the add-on.
