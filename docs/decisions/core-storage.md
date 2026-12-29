# Dynamic storage in Quartz

Quartz core remains safe and no_std. It links alloc for variable-length kernel metadata. It has no general-purpose application heap. At boot the x86 adapter permanently reserves one sixteenth of the selected contiguous RAM span, rounded down to 2 MiB chunks and capped at 64 MiB. This requires at least 32 MiB in that span. The supervisor maps the reserved frames writable and non-executable, separately from the read-only direct map. Runs round up to 4 KiB and can span multiple bitmap words. A failed claim releases only its own partial run. Arena exhaustion and fragmentation can reject an otherwise affordable request. Allocation limits on another HAL require separate review.

## Allowed growth

Every production buffer starts empty. The single mem::reserve helper checks size arithmetic and alignment, takes a debit including the rounded metadata cost, then calls try_reserve_exact once. The owning record holds the debit. A failed reservation releases it. Capacity requests and all insertions run under exclusive kernel access. A paid block never supplies free slots to a different budget.

| Buffer | Payer and bound | Reclamation |
| --- | --- | --- |
| CSpace directory | Supervisor, preallocated to the page count passed at creation. Each new page descriptor must fit that limit. | Destroying the directory releases generation tombstones. |
| Capability rows | Handle owner, one page containing both entries and lineage nodes. Initialize exactly WIDTH rows. | Release on the final node. Closed issuers remain only while linked descendants or live resources need them. CPU mappings keep their two issuer snapshots through teardown. Queued resources hold an issuer explicitly and release on completion. Revoke clears matching holds, records the next child ticket to reject delayed releases and drains cancelled_holds from queue storage for other authorities in the same request. Hooks must return the entire cancelled bundle. Neither path allocates during release. |
| Object, mapping and alias rows | Object or mapping budget, one fallibly allocated packed block at a time. AVL indexes share stable row IDs and track nonfull blocks by payer. | Trim empty blocks after commit or rollback. Keep slots while a failed unmap might require restoration. |
| DMA write aliases | Lease budget pays the row block plus one pin per registration, even for duplicate frames. | Only the paying owner may end a registration after fencing. Device authority and actual fencing are later driver gates. |
| VMO frame numbers | VMO owner pays for all data pages and the rounded vector of frame numbers. Fill at most the reserved count before zeroing. | On failure or final close return every acquired frame and release both costs. |

No Box or general collection growth is authorized. Trace push writes into a fixed ring. Empty Vec construction on teardown does not allocate. The host-only user-copy fake uses standard test storage.

## Steady-state requirements

Trap handling, capability lookup, copy validation and copying, trace emission, revocation and teardown must not grow heap storage. Destruction can return pages. Explicit resource creation, derivation and mapping may allocate under the rules above. Keep future timer, scheduler and IPC fast paths allocation-free by reserving persistent structures at creation or admission. Include failure and cleanup tests for each new payer.

USER-E9 checks rounding, overflow, DMA exhaustion, cleanup and the source inventory. The inventory is a review alarm for common allocation syntax. It cannot prove that an arbitrary new Rust expression or dependency is allocation-free. Review all changes to the helper, reservations, initialization loops, allocator or unsafe boundary independently.


## Process admission and teardown (USER-G5)

The BSP dispatcher has 32 scheduling slots and caps each payer at 16. The trusted payer occupies the recovery slot when init starts. The supervisor precharges space for 128 handle slots per owner across all 32 owners, rounding each owner's directory requirement up to a whole number of handle pages. A full or retired owner cannot borrow another owner's directory space. Bare boot admits one restricted init.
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
a root reservation, range-based lower table
reservations and its own VM objects. The supervisor independently limits physical
page-table growth and the shared capability directory. Each context slab block contains two aligned saved states charged with their rows.
Admission finishes for the entire boot group before the first scheduling decision.

The registry lends a caller only while its generation-checked slot is borrowed.
At termination, switch to the supervisor root before invalidating the process's
leaves, releasing the empty root, closing local slots and reaping the thread.
The G5 lab checks each payer immediately at reap. It also fails each successive
heap request during boot group creation and checks all budgets and physical
frames after rollback. The synthetic failure switch is absent from bare builds.

## Single-core service bounds

IPC-B1 reserves a 1 KiB medium snapshot per thread inside the charged
thread slab. A blocked sender owns that slot until completion. A receiver
can reject the format or capacity without consuming its receive. The BSP
has one pending request per thread and 64 wait registrations. Each payer
has one reserved registration and can compete for extra rows up to a total
of 16. All rows consume queued budget, including the reserved one.

CPU time is charged from selection through address-space setup and user
execution. The 1 ms user quantum starts after switching and publishing the
clock. The original budget, refill boundary and any earlier wake deadline
still apply. Early interrupts never reset the quantum. When a deadline
passes during a syscall, charge service to the caller up to the matching
cutoff and charge wake work to each waiter, excluding idle time.

An owner can populate at most 128 slots in the BSP profile. Each lookup
binary-searches the ordered directory. Tombstones stay inside that owner's
partition. Allocation may reorder directory indices, without relocating
any live slot. The BSP limits the number of scheduling candidates to 32.
The boot profile's page, object and table budgets also bound a request's
affected leaves. Revocation work still grows with the revoked subtree
and its mappings. A separate issuer index avoids a scan of unrelated
regions.

USER-G6 checks a single revoke against 8,000 unrelated regions with
fewer than 256 region comparisons and 4,096 directory steps. It measures
a cold sample and the maximum of eight warm samples on Q35, with no
remaining quota for new allocations. After delayed service, the next
eligible equal-priority peer gets the next selection and the original
payer absorbs the entire interval. These are work and dispatch bounds.
QEMU timing cannot establish a hardware latency guarantee.
