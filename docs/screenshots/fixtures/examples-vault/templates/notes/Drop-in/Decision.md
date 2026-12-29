---
template:
  kind: insert
  key: id
  capture:
    group: "Insert"
tags: [decision]
---
## Decision: {{prompt:What is decided}}

- **Status:** {{prompt:Status|proposed|accepted|rejected}}
- **Date:** {{date}}
- **Decided by:**
  - {{people:Who}}
- **Why:** {{cursor}}
