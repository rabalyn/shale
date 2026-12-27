---
template:
  folder: "Meetings"
  filename: "{{event:date}} {{event:title}}"
  kind: [new-note, capture]
  key: m
  capture:
    target: new-note
title: {{event:title}}
location: {{event:location}}
date: {{event:date}}
tags: [meeting]
---
# {{event:title}}

> [!info] {{event:start:HH:mm}} – {{event:end:HH:mm}}
> {{event:location}}

> [!attendees]
> - [ ] {{event:attendees}}

## Agenda

## Notes

{{event:description}}

## Decisions

## Action items

- [ ] {{cursor}}
