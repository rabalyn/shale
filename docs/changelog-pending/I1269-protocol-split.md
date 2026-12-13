### Internal

- **The protocol crate is split** (#1269, EXT-253): the iCalendar reader and writer, the DAV XML helper, the POSIX TZ rule and the "is this address a robot" rule are crates of their own now (`shale-ical`, `shale-dav`, `shale-tzrule`, `shale-people`), so an add-on links only the helpers it uses; `shale-source-protocol` keeps the wire contract. The secret of a chat session is wiped from memory when it is dropped. Nothing changes for you.
