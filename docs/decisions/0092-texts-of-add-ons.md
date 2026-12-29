# ADR-0092: Texts of add-ons: each brings its own language files and sends keys with values; the core makes the sentence

- **Status**: Proposed (2026-12-29). The direction is the owner's (*owner*, 2026-12-29: an add-on brings its own texts, English as default and German, and says over the protocol what it brings). The details follow the proposal in #1230 and are to be confirmed by the owner. Not built.
- **Date**: 2026-12-29
- **Issues**: #1230; related: #1216 (languages of Shale), #1218 (dates and decimal numbers), #1776 (the first new add-on that starts with it)
- **Specs**: LANG-017 to LANG-030 ([`docs/spec/i18n.md`](../spec/i18n.md)), EXT-577 to EXT-583 ([`docs/spec/addon-api.md`](../spec/addon-api.md))
- **Builds on**: [ADR-0071](0071-i18n-fluent.md) (Fluent, language files as untrusted text), [ADR-0056](0056-addon-api-source-protocol.md) (the protocol), [ADR-0077](0077-addon-sdk-and-two-classes.md) (the SDK)

## Context

The core's `en.ftl` holds about 220 texts of the forge add-on. The other add-ons have their texts in English in the code, and the protocol knows no language. So a new add-on either changes Shale's own files or stays English.

A finished sentence from an add-on has three more faults: it doesn't change with the language until it is asked for again, numbers and dates are written in every add-on's own way, and nothing tells a word of the add-on from a name that came from a server.

## Decision

1. **An add-on ships its language files** in its package, `i18n/<tag>.ftl`, in the format of Shale's own (ADR-0071). English is required, German belongs to every add-on of ours. More languages are more files, from us or from the person.
2. **The add-on sends a key with values, the core makes the text.** A change of the language applies at once, without asking the add-on.
3. **Four kinds of text, each marked on the wire:** a *key* of the add-on, a *common word* of the core, *content* that came from outside, and *plain* text as today. Plain text stays valid, so add-ons move over one at a time.
4. **Every value has a sort**, and the core writes it: count, number, amount, money, day, time, minutes, bytes, content, choice. An add-on never writes "42,80 €" or "25 min" itself.
5. **Content is only ever a value.** It is cleaned, shortened and put in as it is; it can't become a message, a key or a pattern. It isn't translated.
6. **Each add-on has a space of its own.** A key is looked up only in the files of the add-on that sent it. Developers write plain keys without a prefix.
7. **The core words what matters for safety:** permissions, sign-in, loss, overwriting, deleting. An add-on can't replace these sentences, only its name and content appear in them as values.
8. **Common words are a small fixed set**, part of the protocol version and offered by the SDK as constants. They are a kind of their own, so an add-on's own `save` never meets the common one. Within a protocol version none is renamed or removed.
9. **Fallback for each text:** chosen language, its base language, the add-on's English. Never an empty label and never a bare key.
10. **The files are text from outside**, with the limits of LANG-004 to LANG-006, also those of our own add-ons.
11. **What the core still holds of an add-on's interface moves together with its texts**, not twice. The forges are last because they are the largest.

### The first set of common words (*orchestrator*)

Add, All, Back, Cancel, Clear, Close, Copy, Delete, Details, Done, Edit, Error, Loading, More, Name, New, Next, No, None, Open, Open in the browser, Refresh, Remove, Save, Search, Settings, Today, Try again, Undo, Unknown, Yes.

### What the first user needs beyond the proposal of #1230

KitchenOwl showed these; each is general:

- **Amounts.** Servers keep one free text. The core gets the number and unit when the text is understood completely, and the text of the server in every case. It writes the number with the comma or point of the person's language and reads both. "1,000 g" can mean one gram or a thousand, so what can be read in two ways stays a text and is never added up.
- **A fixed set of units** (mg, g, kg, ml, l, piece), so that the core can add up and scale. Any other word is part of a text and is never translated or added up.
- **Money with its own currency**, not that of Shale's language.
- **A day without a time**: a plan for Tuesday must not become Monday in another time zone.
- **Content inside a sentence**: `“Milk” is already on the list`. The marks around it are written in the message, because they differ between languages; the name is a value.
- **Two counts in one sentence**: "from 7 recipes and 1 list". Each count picks its own plural form.
- **Order**: names from a server are sorted by the rules of Shale's language where the core sorts; an order that the server gives is kept.
- **Notes stay as they were written.** A heading that the core writes into a note is in the language of that moment and isn't changed later. Parts are recognised by their marks, never by the heading.

## Consequences

- An add-on's package grows by its two files, Shale's own files lose about 220 texts when the forges move.
- LANG-011 (#1218) is needed first for the day, the time and the decimal number: this ADR adds callers, not a second formatter.
- Labels per language in `[[links]]` (EXT-238) stay valid; new add-ons use keys there too.
- A translator of an add-on needs its files only.

## Alternatives considered

1. **All texts in Shale's files, as #1230 said at first.** Rejected by the owner: the core would name its add-ons.
2. **The add-on makes the sentence, the core tells it the language.** Rejected: all open views would have to be asked again at a change, each add-on needs a formatter and plurals, and content and words can't be told apart.
3. **All keys of Shale open to add-ons.** Rejected: they are internal and change with every version.
4. **A prefix in every key instead of a space for each add-on.** Rejected: a prefix is a habit, not a border; an add-on could name a key of another.
5. **ICU MessageFormat.** Rejected: a second format beside Fluent (ADR-0071).
6. **Translating names that a server delivers.** Rejected: they are the household's data and are written back.
