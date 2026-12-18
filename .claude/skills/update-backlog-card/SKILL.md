---
name: update-backlog-card
description: Edit a backlog.md card's status and add Owner/Started/Evidence/Blocker lines per the working agreement.
---

# Update a backlog card

Status flow: Backlog → Ready → In progress → In review → Done; use Blocked with a concrete `Blocker` line saying what clears it.

1. Edit only the card's `**Status**` word on its `**Priority** … · **Status** X · **Depends on** …` line, in place.
2. After the `- **Check**` line add: `- **Owner**`, `- **Started** <date>`, `- **Evidence**`, and `- **Blocker**` when relevant.
3. Evidence = revision (commit + clean/dirty), exact command, environment, observed outcome, artifact path under `out/`.
   No credentials, raw private logs, hardware report content, or user paths.
4. Keep the header, dependencies, description and criteria intact. Never reuse retired IDs.
5. Only a reviewer moves a card to Done; implementers stop at In review. Parent and epic status roll up from children.
6. Check `cargo xtask cases` still cross-validates (the manifest is checked against card headers).
