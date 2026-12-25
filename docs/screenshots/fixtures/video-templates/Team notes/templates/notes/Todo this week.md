---
template:
  kind: capture
  key: t
  capture:
    target: heading
    file: "Journal/Weekly/{{date:GGGG}}-W{{date:WW}}"
    heading: "Todos"
---
- [ ] {{prompt:Todo}}
