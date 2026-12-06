# Saving a note

```mermaid
sequenceDiagram
    participant U as Person
    participant E as Editor
    participant D as Disk
    U->>E: types
    E->>D: write the file
    D-->>E: saved
    alt the file changed outside
        E->>U: ask what to keep
    else nothing changed
        E-->>U: nothing to say
    end
    Note over E,D: nothing is written until the text changes
```
