# Notes and their kinds

```mermaid
classDiagram
    class Note {
        +String title
        +List~String~ tags
        +save() void
    }
    class Mail {
        +String sender
    }
    class Event {
        +Date start
    }
    Note <|-- Mail
    Note <|-- Event
    Note "1" --> "*" Note : links to
```
