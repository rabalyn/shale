# People and their notes

```mermaid
erDiagram
    PERSON ||--o{ NOTE : writes
    NOTE }o--o{ TAG : has
    PERSON {
        string name PK
        string email
    }
    NOTE {
        string title PK
        date created
    }
```
