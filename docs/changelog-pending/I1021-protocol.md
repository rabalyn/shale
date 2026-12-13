### Internal

- **Protocol 1.2, the chat part**: the add-on protocol gains typed chat payloads, the timeline as a collection per room and thread, the chat commands, trust and verification steps, media and archive files by handle, a flow step that hands the sign-in redirect to the add-on once, the session secret for an add-on's own account, and a request for a host that appears at run time. It is additive: a 1.1 add-on or host works as before. This is the base for moving Matrix into an add-on (#1021).
