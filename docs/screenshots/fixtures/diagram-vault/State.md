# A note's sync state

```mermaid
stateDiagram-v2
    [*] --> Local
    Local --> Syncing: push
    Syncing --> Synced: ok
    Syncing --> Conflict: both changed
    Conflict --> Local: resolved
    Synced --> Local: edited
    Synced --> [*]
```
