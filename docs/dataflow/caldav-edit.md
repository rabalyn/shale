# CalDAV edit dataflow

Writing to a CalDAV calendar: creating and changing (`caldav_put`) and deleting (`caldav_delete`) an event on the server (`Addon::write` and `Addon::remove` in `src/calendar/store/backend.rs`: a `put` and a `delete` of the add-on with the version of the event that was read; the add-on checks the version or, without one, what the server still has, and answers in words), moving an event to another calendar (`save_event` in `src/calendar/store.rs`: write to the new calendar first, then remove from the old one). A conflict (a save or a delete that the server refuses because somebody changed the event meanwhile) is the same two steps with another answer: what the add-on does inside them is its own, and the words come back as the answer of the step. The diagrams are not written by hand: they are recorded from real runs of the caldav-env tests against the seeded Radicale of `tests/caldav-env`, through the add-on, and every arrow goes from the caller to the other side of the step it names (DEV-026, DEV-028).

To regenerate them after a change: `tests/caldav-env/caldav-env.sh up`, then `SHALE_UPDATE_DATAFLOW=1 cargo test -- --ignored addon_caldav::env_tests::store::saving_and_deleting addon_caldav::env_tests::store::moving_an_event`, and commit the result.

<!-- dataflow:begin caldav_put -->
```mermaid
sequenceDiagram
    participant calendar
    participant caldav
    calendar->>caldav: put
```
<!-- dataflow:end caldav_put -->

<!-- dataflow:begin caldav_delete -->
```mermaid
sequenceDiagram
    participant calendar
    participant caldav
    calendar->>caldav: delete
```
<!-- dataflow:end caldav_delete -->

<!-- dataflow:begin caldav_move -->
```mermaid
sequenceDiagram
    participant calendar
    participant caldav
    calendar->>caldav: write_new
    rect rgba(127, 127, 127, 0.12)
        Note over calendar: caldav_put
        calendar->>caldav: caldav_put.put
    end
    calendar->>caldav: remove_old
    rect rgba(127, 127, 127, 0.12)
        Note over calendar: caldav_delete
        calendar->>caldav: caldav_delete.delete
    end
```
<!-- dataflow:end caldav_move -->
