---
type: board
card-shows: due, status, priority, tags
---
# Sprint

## Backlog
query: #todo -status:doing
sort: priority desc, due asc

## Doing
query: status:doing
drop: status: doing
sort: due asc

## Review
query: status:review

## Done
query: status:done
done: true

## Broken
query: (status:doing

## Pinned by hand
- [[Release notes]]
- [[Missing card]]
