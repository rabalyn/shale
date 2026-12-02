# Release plan

The editor draws a diagram in place of its block while the cursor is somewhere else. Put the cursor in the block to edit its code.

```mermaid
flowchart LR
    Idea([An idea]) --> Draft[Write the draft]
    Draft --> Review{Good enough?}
    Review -->|no| Draft
    Review -->|yes| Publish((Publish))
```

The text goes on below the diagram.
