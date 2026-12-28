# ADR-0090: Modules and systems are loosely coupled; a tight coupling needs the owner's approval

- **Status**: Accepted (*owner*, 2026-12-28)
- **Date**: 2026-12-28
- **Issues**: #1633 (the later split of the core), #1743 (the first case), #1106
- **Specs**: DEV-241, DEV-124 ([`docs/spec/engineering.md`](../spec/engineering.md))
- **Builds on**: [ADR-0066](0066-ui-structure.md) (four layers), [ADR-0056](0056-addon-api-source-protocol.md) (add-ons)

## Context

The model of devices, ports and cables found on a drawing was written inside the code of one file format, though it has to serve several. Every rule built on it would have been written twice. The owner wants all modules and systems designed so that one can be changed, tested or replaced without knowing the others.

## Decision

1. **New modules and systems are designed loosely coupled.** The data and its rules know no view, no editor, no file format, no server and no add-on. These come in through a small interface; what one of them cannot do is said by it, not known by the rule.
2. **A tight coupling needs a strong argument and the owner's approval, before it is built.** The proposal says what is coupled, why the loose way is not good enough (with a measurement, if speed or memory is the reason), what it costs later and how it could be undone. Until the approval the loose way is built, or the part waits. No session, helper or orchestrator approves in the owner's place, also not as "decided by the orchestrator".
3. **Approved couplings are listed** in the table below, with the date and the reason. A new exception in `tests/layers.txt` names its line in this table.
4. **What is coupled today stays until the core is split** (#1633). It is no reason to stop or to rebuild: a fix or feature in such code works as the code does, makes the coupling no worse, and does not take it apart on the side. The exceptions of `tests/layers.txt` of this date need no approval afterwards; the list only shrinks. A coupling that is found and not listed there is noted in #1633.
5. **When new work needs a part that is coupled today**, the new part gets its own clean interface and one thin adapter to the old code, so that the split later only touches the adapter.

## Approved couplings

| Date | From, to | Reason |
|---|---|---|
| | none | |

## Consequences

- A design (an ADR or the spec rows of a feature) says what the part knows of others and what the others know of it. A review asks for it.
- A small interface can cost a little code twice. That is accepted; a cost in speed or memory that can be measured is a question for the owner.
- The test of DEV-124 sees uses between modules by name. Couplings by data, or inside one module, are found by review only.

## Alternatives considered

1. **Take the couplings of today apart now.** Rejected: it would mix with every open branch; the order of #1633 stays.
2. **A rule without approvals.** Rejected: the exceptions grow one good reason at a time.
