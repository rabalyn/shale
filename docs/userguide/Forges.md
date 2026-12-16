---
features:
  - "Forges: issues, pull requests, commits and CI of your forge accounts"
created: 2026-12-15T18:00:00+01:00
---
Read the issues, pull requests, commits and CI runs of your code forges next to your notes. **Forges** works with GitHub, Gitea, Forgejo, Codeberg (which is a Forgejo) and GitLab. Back to [[Start here]]; every setting is in [[Settings reference]].

**Shale only reads.** You can look at everything a token may see, open an item in your browser and copy its link, but nothing can be written to a forge from Shale yet: no comment, no new issue, no closing. Making a note per item (**Follow**) is not there yet either; the button is hidden until it is.

Forges is an **add-on** (see [[Add-ons]]). It runs in a sandbox of its own without any network access: every request to your forge goes through Shale, which adds your token, and only Shale sends requests. Without the add-on, or while it is switched off, the Forges section of the sidebar and the Forges tab say so and have a button to the add-on's page.

# Set it up

1. In your forge, make a **personal access token** with the fewest rights that work, which means **read only**. On GitHub a fine-grained token with *Issues*, *Pull requests*, *Contents* and *Actions* set to read; on GitLab the scope `read_api`; on Gitea and Forgejo `read:issue` and `read:repository`. A token that can read only cannot change anything on the forge, whatever you set in Shale.
2. **Settings → Add-ons**: switch **Forges** on, then open its page and choose **Add an account.** Give it a name and the address of the forge (`https://github.com`, `https://codeberg.org`, or the address of your own Gitea, Forgejo or GitLab), the **kind of forge** (`github`, `gitea`, `forgejo` or `gitlab`) and the token. The token goes to the **system keyring**, never to a file: without a keyring Shale tells you so and does not save it.
3. Under **Repositories to follow** list the repositories you want, as `owner/name` (on GitLab `group/project`). Without any, the repositories the token can see are offered.
4. **Check the account** says who the token belongs to and what it reaches. A refused token, an address that cannot be reached and a certificate that is not trusted each have their own message.

The account form has no setting for writing and none for how often Shale looks for changes: nothing writes to a forge yet, and a list is asked for again when you open or refresh it, not by a timer.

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

# The command palette

With a forge account, the command palette (Ctrl+Shift+P) has three commands. **Forge: open issue…** asks for one of your followed repositories and then the number of the issue (`12` or `#12`) and opens it with its detail. **Forge: open repo…** asks for one of your followed repositories, or any other repository of the account, and opens its issues. **Forge: refresh** asks the forge again for the list in the tab you are looking at, and for the item open in it.

The views never make you wait: while an answer is on its way you see "Loading…", and when the add-on is not running you see that, with what was loaded before.

# Privacy

Shale sends requests to the forges you added and to nobody else, and only to read. The token is kept in the system keyring and is never written into the settings file, a note, a log or a message of the add-on.
