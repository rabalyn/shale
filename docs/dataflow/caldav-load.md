# CalDAV loading dataflow

Loading one calendar of an account of the CalDAV add-on into the calendar store (`Addon::load` in `src/calendar/store/backend.rs`, started by `refresh_source` in `src/calendar/store.rs`): the add-on is asked for the changes of the calendar since the token the host kept, and it asks the server whether the calendar changed and fetches its events if it did (the add-on's own steps are in its crate, `crates/shale-addon-caldav/`). The diagram is not written by hand: it is recorded from a real run of the caldav-env test against the seeded Radicale of `tests/caldav-env`, through the add-on in process and as the real helper (DEV-026, DEV-028). The finding of the calendars of an account (what `discover` of the old client was) is the add-on's `collections` answer, which the settings of the calendars ask for; it has no diagram of its own any more.

To regenerate it after a change: `tests/caldav-env/caldav-env.sh up`, then `SHALE_UPDATE_DATAFLOW=1 cargo test -- --ignored addon_caldav::env_tests::store::the_store_shows_the_seeded_calendars`, and commit the result.

<!-- dataflow:begin caldav_load -->
```mermaid
sequenceDiagram
    participant calendar
    participant caldav
    calendar->>caldav: fetch_events
```
<!-- dataflow:end caldav_load -->
