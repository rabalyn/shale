---
template:
  folder: "Meetings"
  filename: "{{event:date}} {{event:title}}"
  kind: [new-note]
  key: m
title: {{event:title}}
date: {{event:date}}
tags: [meeting]
---
# {{event:title}}

> [!info] {{event:start:HH:mm}} – {{event:end:HH:mm}}
> {{event:location}}

## Attendees

- [ ] {{event:attendees}}

## Agenda

- Flickering room panel
- Who does what

## Project team

{{cursor}}

## Notes
