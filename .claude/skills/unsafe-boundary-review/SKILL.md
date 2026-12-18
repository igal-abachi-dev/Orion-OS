---
name: unsafe-boundary-review
description: Checklist for reviewing any unsafe, assembly, MMIO, DMA, or page-table code before a card is marked Done.
---

# Unsafe boundary review

- Lives only in a crate classified `audited-unsafe` in `profiles/lab/layering.json`; `cargo xtask layering` lists the inventory.
- Every `unsafe` block has an adjacent `// SAFETY:` comment stating the invariant, who upholds it, and what breaks it.
- The unsafe surface is the smallest safe wrapper possible; callers cannot violate invariants through the public API.
- No ambient authority: access arrives as a capability/grant; DMA and MMIO windows are bounded and revocable.
- Alignment, aliasing, lifetimes, uninitialised memory, volatile ordering, interrupt/SMP reentrancy and panic-in-unsafe are each addressed.
- A host test or Miri-style test exercises the invariant; a QEMU case exercises the hardware path.
- Reviewer is independent of the author and records the decision with the card's Evidence.
