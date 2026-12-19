---
features:
  - "Forges: issues, pull requests, commits and CI of your forge accounts"
created: 2026-12-15T18:00:00+01:00
---
Read the issues, pull requests, commits and CI runs of your code forges next to your notes. **Forges** works with GitHub, Gitea, Forgejo, Codeberg (which is a Forgejo) and GitLab. Back to [[Start here]]; every setting is in [[Settings reference]].

**Shale reads from your forge.** You can open an item in the browser, copy its link, or use **Follow** to keep a note in your vault. Following an item leaves the forge unchanged.

Forges is an **add-on** (see [[Add-ons]]). It runs in a sandbox of its own without any network access: every request to your forge goes through Shale, which adds your token, and only Shale sends requests. Without the add-on, or while it is switched off, the Forges section of the sidebar and the Forges tab say so and have a button to the add-on's page.

# Set it up

1. In your forge, make a **personal access token** with the fewest rights that work, which means **read only**. On GitHub a fine-grained token with *Issues*, *Pull requests*, *Contents* and *Actions* set to read; on GitLab the scope `read_api`; on Gitea and Forgejo `read:issue` and `read:repository`. A token that can read only cannot change anything on the forge, whatever you set in Shale.
2. **Settings → Add-ons**: switch **Forges** on, then open its page and choose **Add an account.** Give it a name and the address of the forge (`https://github.com`, `https://codeberg.org`, or the address of your own Gitea, Forgejo or GitLab), the **kind of forge** (`github`, `gitea`, `forgejo` or `gitlab`) and the token. The token goes to the **system keyring**, never to a file: without a keyring Shale tells you so and does not save it.
3. Under **Repositories to follow** list the repositories you want, as `owner/name` (on GitLab `group/project`). Without any, the repositories the token can see are offered. **Search with `g:`, the completion after `[[g ` and the chips of links in notes need this list: only the repositories in it are kept in Shale's index** (see "The index" below).
4. **Check the account** says who the token belongs to and what it reaches. A refused token, an address that cannot be reached and a certificate that is not trusted each have their own message.
5. Save the account and choose **Sync now**. Open **Forges** and select a repository to browse its issues or pull requests. After the first sync, try `g:` in search or type `[[g ` in a note. **Look for changes every (minutes)** controls background updates.

# The Forges section

The **Forges** icon in the ribbon (a forking line) comes once the first account exists; a person who takes it off the ribbon does not get it back by itself. The section lists your accounts with the kind of forge in words, and a red dot when the latest run in Actions of a followed repository failed (the first run of the repository's Actions list). Under an account are the followed repositories, each with **Issues**, **Pull requests**, **Commits** and **Actions**, and the word "failed" at Actions when the latest run failed. Beside Issues and Pull requests is the number the forge reports for the repository: Gitea and Forgejo give both. GitHub and GitLab give no number of pull requests, so Pull requests shows 0 there, and GitHub's number beside Issues includes its pull requests. **All repos…** opens a picker over every repository of the account. A click opens the list in a tab; Shift+click or a middle click opens a tab of its own.

# The list

- Filter chips: **Open / Closed / All**, **Mine**, **Assigned**, **Review requested** (pull requests) and **Label**. The **Label** menu lists the labels of the pages that are loaded as checks. When you check more than one, the switch at the bottom of the menu says how they are joined: **Any of these** (the default: an item shows when it has at least one of the labels) or **All of these** (it must have every one). The chip names the join: `Label: bug or ui`, `Label: bug and ui`. The choice is kept per list. GitLab can only filter **All of these** itself and Gitea and Forgejo only **Any of these**. For the other join Shale does the work: on GitLab it asks once for each checked label and merges the answers, on Gitea and Forgejo it asks for any of the labels and hides the items that lack one. Then a page can be shorter than usual and the count is not exact, and the footer says so.
- The filter box narrows the page you see at once; Enter asks the forge to search for the text.
- A row shows the state as an icon **and** a word, the number, the title, labels, the author, how long ago and the number of comments. A run in Actions also has a CI chip with its state in words. The commits list shows the short id and the subject; Actions shows the workflow, the branch and what started the run.
- `j` and `k` move, Enter opens the item, `n` and `p` turn the page, `/` goes to the filter box. **Review requested** is on the pull request lists; GitLab has no such filter, so on a GitLab account the chip has no effect. The footer says how many items are shown, when the list was updated and, when it is older than it should be, that it is refreshing.

In **Commits**, use the branch picker above the list to see the history of another branch. **Default branch** follows the repository’s current default. Switching branches starts at the first page.

# The detail

Choosing an item shows it in a split on the right, or in the place of the list in a narrow window, with a **Back** button.

- The title, the state, labels, the people it is assigned to and the milestone. For a pull request its branch. The CI result of a pull request, an issue or a commit is not shown yet: the views do not ask the forge for the checks of a commit. CI shows for the runs in **Actions**: a row has the state of the run in words, and opening a run shows it as one **CI** chip with that state (no chip per job yet), which opens the run in your browser.
- The text of the item and then its **comments**, thirty at a time: **More comments** loads the next ones.
- **Open in browser**, **Copy link** and **Copy as Markdown link**.

Everything a forge sends is treated as **untrusted text**. Control characters and characters that turn text around are taken out of titles and names. A text is shown as plain text: `[[links]]` and `![[embeds]]` of your vault stay words, raw HTML is not drawn, a picture is only a link and is never loaded by itself, and a link opens only if it is a web address.

The views never make you wait: while an answer is on its way you see "Loading…", and when the add-on is not running you see that, with what was loaded before.

# Search and links in notes

The items of your followed repositories are kept on this computer, so looking for them never waits for the forge. **Without repositories to follow nothing is kept**, and so there is no search, no completion and no chip: name them in the account.

- **Search.** In the search over everything, `g:` finds issues, pull requests, commits and repositories by title, number, label, author and repository. A number comes first when you type it exactly: `1062`, `#1062`, `shale#1062`. Pick a line and the item opens in **Forges**. When you stop typing for a moment, the forge's own search adds what is not kept here, below the others. **`g:` sends the words you type to the forge; a plain search over everything never does, it only looks in what is kept on this computer.**
- **`[[g ` in a note.** Type `[[g ` and some words. The list shows your followed repositories first, then what you looked at lately, open items before closed ones. Pick one (Enter, Tab or a click) and what you typed is replaced by an ordinary Markdown link to the forge, `[shale#1062](https://…)`, or with the title in it when the setting **Label of links** (in the settings of the Forges add-on) is `title`. The words of a title are kept readable, but a few signs that Shale reads as markup in a note (`#`, `%`, `=`, `*`, `_`, `@`, `:` and the like) are replaced by look-alikes, so a title can never make a tag, a comment or a task date in your note. Nothing else in the note changes, and the link is only an address, so the note works without the add-on. If another add-on already uses `g` after `[[`, Shale tells you once; choose another one with the setting **Prefix after [[** (one to eight letters or digits); Shale tells you at once when what you typed cannot be a prefix or is taken.
- **Chips.** In the reading view, a forge address of a followed repository looks like `● shale#1062 Add-on search, open`: the state as a sign **and** in words. If you wrote your own words in the link, they stay, with the sign before them. Rest the pointer on it for a card with the title, state, labels, last change and CI. A click opens the item in **Forges**; Ctrl+click (Cmd on a Mac) opens the browser. In the editor the same card and click work (Shift+click for the browser) and the address stays as you wrote it. A chip is only a look: the text of the note never changes, so the editor, the search over everything, export, publishing and printing give the address. The find bar of the reading view looks in the words that are drawn, so a part of an address is not found where a chip is; use the search over everything or the editor for that. An address of another server, or of an item that is not kept here, stays an ordinary link, and so does every address when the add-on is off.

# Privacy

Shale sends requests to the forges you added and to nobody else, and only to read. The token is kept in the system keyring and is never written into the settings file, a note, a log or a message of the add-on.

## The index of your repositories

For every repository in **Repositories to follow**, Shale keeps a small index on your computer: its open issues and pull requests, everything changed in the last 12 months, the repository itself, its last 100 commits and the CI state of the newest one. The index holds titles, labels, people, states and times (no bodies, no comments) and is there offline. Without a list nothing is indexed. **Look for changes every (minutes)** in the account says how often Shale brings it up to date while it runs (5 by default, 2 to 1440; 0 means only when Shale starts and when you press **Sync now**); a forge view that is open also asks when the last run is a minute old. The run waits for what you open, takes one request at a time and stops when the token's quota is nearly used up, so the views keep it. A repository that Shale cannot find keeps what it had and the account's row says so. Shale keeps the newest 5,000 issues and pull requests per repository. If the next repository would take the run over 20,000 items, Shale starts with it next time. Removing an account takes its entries out of the index.

## Follow: a note per item

**Follow** in the detail of an issue or a pull request makes **one note** of it in your vault, only when you click it, and never writes anything to the forge. The first time, Shale asks whether the forge add-on may write into its folder. The note has the item's account, name (`owner/name#1062`), address, state, labels, author, time of the last change and title in its properties, the description and a link to the forge, and your own part under **My notes**, which Shale never touches. No comments are copied. The description is text of a stranger: it is shown as text, so a heading, a tag, a task, a `[[link]]`, a picture from an address, a formula or a code block that names a kind in it cannot do anything in your vault. When the note is there the button says **Open the note**; there is no list of followed items, the note is the state. **The note is kept up to date**: after each run of the account's index, and when you open the vault, Shale compares your followed notes with the index and updates the ones the forge changed, one after the other and quietly, on the computer that syncs the vault and while the forge add-on is on. An update changes only what the forge owns (the properties and the description); your part under **My notes** and anything you edited in an owned part stay as they are, and a note you deleted stays deleted: an update never makes a note. A repository that is not in the account's list is followed too, but its note is not kept up to date (the button's hover text says so). If an item has a description with a code block that is never closed, Shale closes it, so it cannot swallow the link below it or your own part.
