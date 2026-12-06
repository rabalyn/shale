# Release checklist

A flowchart with node shapes, edge labels, a subgraph and a class:

```mermaid
flowchart LR
    Start([Plan the release]) --> Build[Build and test]
    subgraph Checks
        direction TB
        Build --> Docs{Docs up to date?}
        Docs -->|no| Fix[Update the docs]
        Fix --> Docs
    end
    Docs -->|yes| Tag[(Tag the release)]
    Tag --> Done((Done))
    classDef good fill:#d4edda,stroke:#2e7d32
    class Done good
```
