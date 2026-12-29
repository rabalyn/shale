### Internal

- The six add-ons (Zammad, CalDAV, XWiki, DokuWiki, Typst and Matrix) now share one add-on SDK, `shale-addon-sdk` (#1269): the request loop, the calls to the host, the retry waits and the test host were copies in each add-on. Each add-on also runs a common conformance test of the protocol.
- Small changes you could notice: an add-on now checks the host's greeting and refuses a host whose protocol it cannot speak, which Matrix did not do before (it now says so and keeps running); and a request that fails inside an add-on is answered with an error instead of leaving the request open.
