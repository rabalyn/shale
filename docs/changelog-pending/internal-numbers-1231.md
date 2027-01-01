### Internal

- Add-ons get the page links of a web answer (the `Link` header) and are told "not modified" when nothing changed at the server; the Forges add-on uses both to read long lists and to save requests (#1330).
- The decisions and the specification of the Forges add-on (ADR-0081, `docs/spec/forges.md`, #1328) and of file formats and diagrams that add-ons bring (ADR-0083, #1428) are written down.
- Tests: the XWiki test servers record every request, which proves that the add-on never deletes a page (#1196); the Forges add-on is tested behind Shale's own host (#1467); the test that finds uses of add-ons in the core knows that the chat belongs to the core (#1322).
- The random name of the file that holds a value waiting for your answer can no longer look like a phone number to the check for personal data before a push (#1838).
- The chat window and the data usage page still call the add-on code directly; taking that apart is open (#1268).
