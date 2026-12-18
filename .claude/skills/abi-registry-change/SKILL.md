---
name: abi-registry-change
description: Change the Quartz syscall/object ABI, wire formats or capability rights safely. Use for any quartz-abi edit.
---

# ABI registry change

1. Read `plan.md` "Objects, authority and ABI" and the grant matrix. ABI changes are never silent.
2. Add or change entries in the registry, not ad hoc: stable numeric IDs, never reuse retired ones, explicit sizes and alignment.
3. Layouts: `#[repr(C)]`/fixed-width integers, no padding surprises, endianness stated; add size/offset golden tests.
4. Rights are explicit and monotonic: a handle can only lose rights when derived. Add a test for denied and for escalated attempts.
5. Version negotiation or a documented break; update `QA` ABI-stability fixtures when they exist.
6. Run `abi-guardian` over the diff, then `cargo xtask ci`.
