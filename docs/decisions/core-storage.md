# Dynamic storage in Quartz

Quartz core remains safe and no_std. It links alloc for variable-length kernel metadata. It has no general-purpose application heap. The x86 adapter owns a 4 MiB supervisor-only arena, rounds each allocation to whole 4 KiB pages and can satisfy at most 64 consecutive pages within one bitmap word. Arena exhaustion and fragmentation can reject an otherwise affordable request. Allocation limits on another HAL require separate review.

## Allowed growth

Every production buffer starts empty. The single mem::reserve helper checks size arithmetic and alignment, takes a debit including the rounded metadata cost, then calls try_reserve_exact once. The owning record holds the debit. A failed reservation releases it. Capacity requests and all insertions run under exclusive kernel access. A paid block never supplies free slots to a different budget.

| Buffer | Payer and bound | Reclamation |
| --- | --- | --- |
| CSpace directory | Supervisor, preallocated to the page count passed at creation. Each new page descriptor must fit that limit. | Destroying the directory releases generation tombstones. |
| Capability rows | Handle owner, one page containing both entries and lineage nodes. Initialize exactly WIDTH rows. | Release on the final node. Closed issuers remain only while linked descendants or live resources need them. CPU mappings keep their two issuer snapshots through teardown. Queued resources hold an issuer explicitly and release on completion. Revoke clears matching holds, records the next child ticket to reject delayed releases and drains cancelled_holds from queue storage for other authorities in the same request. Hooks must return the entire cancelled bundle. Neither path allocates during release. |
| Object, mapping and alias rows | Object or mapping budget, one fallibly allocated link containing a fixed block, rounded to pages. Each link receives exactly one push. | Trim empty blocks after commit or rollback. Drop iteratively. Keep slots while a failed unmap might require restoration. |
| DMA write aliases | Lease budget pays the row block plus one pin per registration, even for duplicate frames. | Only the paying owner may end a registration after fencing. Device authority and actual fencing are later driver gates. |
| VMO frame numbers | VMO owner pays for all data pages and the rounded vector of frame numbers. Fill at most the reserved count before zeroing. | On failure or final close return every acquired frame and release both costs. |

No Box or general collection growth is authorized. Trace push writes into a fixed ring. Empty Vec construction on teardown does not allocate. The host-only user-copy fake uses standard test storage.

## Steady-state requirements

Trap handling, capability lookup, copy validation and copying, trace emission, revocation and teardown must not grow heap storage. Destruction can return pages. Explicit resource creation, derivation and mapping may allocate under the rules above. Keep future timer, scheduler and IPC fast paths allocation-free by reserving persistent structures at creation or admission. Include failure and cleanup tests for each new payer.

USER-E9 checks rounding, overflow, DMA exhaustion, cleanup and the source inventory. The inventory is a review alarm for common allocation syntax. It cannot prove that an arbitrary new Rust expression or dependency is allocation-free. Review all changes to the helper, reservations, initialization loops, allocator or unsafe boundary independently.


## Process admission and teardown (USER-G5)

The BSP dispatcher has eight scheduling slots. Bare boot admits one restricted init.
The same registry schedules the two-process G5 lab, G9 workers, G10's
three-process group and the 13 supervised launches. Each process has its
own root, frames and local handle namespace. The supervisor and its one
outstanding child share a paying budget and have distinct refillable CPU
quotas. Admission returns immediately. A generation-checked thread ID
associates the supervisor with its child. Completion records a report without
writing any saved supervisor registers. Cancellation retires the child before
the next scheduling decision. The child root
is reserved for reuse until manager teardown. Its leaves and the child's
handles must be gone when the final management handle closes.

G10 exercises the same loop twice. The first group runs three processes,
including two threads sharing a root. The second runs the full supervision
suite with 256 voluntary yields each from the manager and its first child.
The manager stops a non-yielding second child after timer preemption.
The former pass counters have no role in dispatch or eligibility.

The process budget pays for process and context slab rows, a thread charge,
the extended-state reservation, a root reservation, range-based lower table
reservations and its own VM objects. The supervisor independently limits physical
page-table growth and the shared capability directory. The extended-state
reservation is conservative while the saved area sits inside a slab row.
Admission finishes for the entire boot group before the first scheduling decision.

The registry lends a caller only while its generation-checked slot is borrowed.
At termination, switch to the supervisor root before invalidating the process's
leaves, releasing the empty root, closing local slots and reaping the thread.
The G5 lab checks each payer immediately at reap. It also fails each successive
heap request during boot group creation and checks all budgets and physical
frames after rollback. The synthetic failure switch is absent from bare builds.
