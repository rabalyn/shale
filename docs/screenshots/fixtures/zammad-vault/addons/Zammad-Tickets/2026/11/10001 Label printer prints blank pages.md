---
type: zammad-ticket
zammad-account: Support
zammad-id: 1
zammad-url: https://helpdesk.example.com/#ticket/zoom/1
number: "10001"
title: Label printer prints blank pages
state: open
zammad-state-type: open
priority: 3 high
group: Printers
owner: "[[addons/Zammad-Kontakte/2026/09/Mira Okafor|Mira Okafor]]"
customer: "[[addons/Zammad-Kontakte/2026/09/Lena Brandt|Lena Brandt]]"
people: ["[[addons/Zammad-Kontakte/2026/09/Lena Brandt|Lena Brandt]]", "[[addons/Zammad-Kontakte/2026/09/Mira Okafor|Mira Okafor]]"]
tags: [zammad/printer]
organization: Brandt Logistics
created: 2026-11-10T08:42:00Z
updated: 2026-11-10T10:02:00Z
articles: 4
zammad-queries: [all]
zammad-updated-at: 2026-11-10T10:02:00.000Z
zammad-hash: 90982d45c55119f5c33e4ffbe8a8686e
---

# Label printer prints blank pages

## 1. Lena Brandt, 2026-11-10 08:42, mail

```zammad-article
id: 5001
sender: Customer
type: email
internal: false
from: Lena Brandt <lena.brandt@brandt-logistics.example>
to: support@helpdesk.example
subject: Ticket
date: 2026-11-10T08:42:00Z
callout: zammad-in
```

> [!zammad-in] From the customer
> Hello,
>
> the label printer at the dispatch desk prints blank pages since this morning. The roll is new and the test page from the printer menu is fine.
>
> The log is attached.
>
> [printer-log.txt](<addons/Zammad-Tickets/data/2026/11/10001 files/printer-log.txt>)
>
> Best regards,
> Lena Brandt

## 2. Mira Okafor, 2026-11-10 09:15, mail

```zammad-article
id: 5002
sender: Agent
type: email
internal: false
from: Mira Okafor <mira.okafor@helpdesk.example>
to: Lena Brandt <lena.brandt@brandt-logistics.example>
subject: Ticket
date: 2026-11-10T09:15:00Z
callout: zammad-out
```

> [!zammad-out] To the customer
> Hello Lena,
>
> thanks for the log. The driver was updated last night, and the new one sends the wrong paper size to this model. I have set the size by hand in the queue.
>
> Could you print one label and tell me whether it works?
>
> Kind regards,
> Mira Okafor

## 3. Mira Okafor, 2026-11-10 09:20, note

```zammad-article
id: 5003
sender: Agent
type: note
internal: true
from: Mira Okafor
to: 
subject: Ticket
date: 2026-11-10T09:20:00Z
callout: zammad-internal
```

> [!zammad-internal] Internal
> Same driver problem as in the toner ticket: check the other desks on Monday.

## 4. Lena Brandt, 2026-11-10 10:02, mail

```zammad-article
id: 5004
sender: Customer
type: email
internal: false
from: Lena Brandt <lena.brandt@brandt-logistics.example>
to: support@helpdesk.example
subject: Ticket
date: 2026-11-10T10:02:00Z
callout: zammad-in
```

> [!zammad-in] From the customer
> It prints now, thank you!

## My notes
Check the second printer on Monday and ask Felix.
