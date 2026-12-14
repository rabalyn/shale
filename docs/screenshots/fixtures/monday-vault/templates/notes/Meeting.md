---
template:
  folder: "Meetings"
  filename: "{{event:date}} {{event:title}}"
  kind: [new-note, capture]
  key: m
  capture:
    target: new-note
title: {{event:title}}
date: {{event:date}}
tags: [meeting]
---
# {{event:title}}

> [!info] {{event:title}}
> {{event:start:HH:mm}} – {{event:end:HH:mm}} · {{event:location}}

## Attendees

- {{event:attendees}}

## Agenda

- {{cursor}}

## Notes

## Action items

- 
