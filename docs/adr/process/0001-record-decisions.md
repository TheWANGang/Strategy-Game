# ADR 0001: Record decisions before building on them

Status: **Proposed**

## Context

Several people will work on separate crates at the same time. Work in one crate
often depends on a decision that affects others: the transport, the authority model,
the wire format. If those decisions live in chat or in someone's head, people build
against different assumptions and find out late.

## Decision

- Decisions that affect more than one crate, or are expensive to reverse, are written
  as an ADR in the folder for its category under `docs/adr`, using `template.md`.
  Numbers are global across categories. The categories and how to number a new
  record are described in `docs/adr/README.md`.
- An ADR starts as **Proposed** and is discussed in its pull request. It becomes
  **Accepted** when the group agrees, and only then is work built on it merged.
- Accepted ADRs are not edited to change their meaning. A new ADR supersedes them,
  and the old one is marked **Superseded by NNNN**.
- Open questions that block work are listed in `docs/adr/README.md` until they get an ADR.
- Exploratory code is welcome before a decision, on a branch, to inform it. It isn't
  merged into `main` until the decision is accepted.

## Consequences

Slower to start; fewer rewrites. Anyone can see why the code is the way it is.

## Alternatives considered

- Decide in chat: fast, but the reasoning is lost and new contributors can't find it.
- Decide by implementing: the first implementation becomes the decision by default.
