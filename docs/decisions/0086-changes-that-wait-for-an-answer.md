# ADR-0086: Changes that wait for the person's answer

- **Status**: Accepted (*owner*: the wish and the rules 2026-12-16, the view as sketched 2026-12-23; where the values are kept: decided by the orchestrator, owner to confirm)
- **Date**: 2026-12-23
- **Issue**: #1499 (refs #1442, #1443, #1253)
- **Specs**: PPL-060 to PPL-069 ([`docs/spec/features.md`](../spec/features.md)), NAV-083 to NAV-085 ([`docs/spec/links-and-editor.md`](../spec/links-and-editor.md))
- **Builds on**: [ADR-0003](0003-data-safety.md), [ADR-0008](0008-git-sync.md), [ADR-0076](0076-people-identities.md)

## Context

A change from elsewhere can need the person: two devices gave one field two values, a ticket system has a new phone number, a
group lost a member that a note still lists. The owner wants one place to approve or decline them, the same answers in the
note, and a search that finds a value before it is accepted.

## Decision

**1. Only what is written nowhere else is stored.**

| Kind | Where the waiting value is | Stored by this feature |
|---|---|---|
| Two devices changed one field (SYNC-133) | nowhere, once the note holds the other value | the value |
| A source is asking to bring back a forgotten person | nowhere | the question, without the data that was forgotten |
| New data of a ticket system or another source | in the note or the keys of that source | nothing; the entry is computed by comparing |
| Added or removed people in a note's group block | in the note's marked lines (PPL-043) | nothing; the entry is read from the lines |

"Keep mine" for new data of a source needs a memory, or the same question comes back: that answer is stored.

**2. Stored in the address book itself**, in the hidden folder `.waiting/` of the book, one small file for each question or
answer. So it is synced exactly when the person's note is synced, and the rule that keeps a private book out of git (SYNC-089)
and the check before a push (SYNC-092) cover it with no rule of their own.

**3. One file for each entry, never one list.** Two devices that add or answer different entries touch different files, so git
has nothing to merge.

**4. An answer counts on all devices** that share the book. In a vault whose book is not synced, each device asks for itself.

## Alternatives

- **`.shale/`**: it is always synced, so a phone number of a book that is kept out of git would reach the server. Rejected.
- **A key in the person's note**: the values would be exported and shown as the person's data, and every new question would be
  a change of the note that can conflict itself. Rejected.
- **Only on this device**: the other device would not know that a value waits, and a lost computer would lose it. Rejected.
- **Keep the conflict copies (SYNC-008)**: safe, but a whole second note for one phone number, answered by hand. It stays for
  everything this feature does not cover, such as the text below the properties.

## Consequences

- A device with an older Shale ignores the folder; its own merges still make conflict copies.
- Older versions in the git history still hold a declined value, as they do for every note. The guide says so.
