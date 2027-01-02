# USER-F11 panic path review

Quartz treats an untrusted argument, exhausted budget or invalid return frame as a typed failure. A corrupted ownership ledger or an inability to restore known good privileged state is a kernel failure. Returning to an untrusted task in that state could expose the wrong memory.

## Review scope

The [site inventory](panic-sites.txt) records normalized explicit fail-stop expressions in core, ABI and the x86 execution, return, user mapping and copy adapters. Run `cargo test --locked --target-dir target/host-tests -p xtask --test panic_sites`. On change it writes the observed list under `out/evidence/review/`. Review the affected invariant and its negative tests before updating the checked-in list. Host-only tests in separate files are excluded. The inline allocation, stopped-budget and ticket tests and compile-time layout assertions do not run in the guest.

| Code and sites | What enforces the invariant | Failure and test coverage |
| --- | --- | --- |
| ABI wire word extraction, process and startup records | Fixed v0 sizes precede reads. Counts cap handles and messages before offsets are formed. v1 checks length, alignment of rows, grant kind, mandatory features and zero tail. The archived segment decoder takes five complete words from each 40-byte row. | Bad lengths, version, grant and entry return errors. ABI wire and USER-E4 tests. |
| Syscall dispatch, capability slot and object release | Decode the operation and local generation before lookup. The exclusive CSpace borrow spans publication and removal. A slot holds one strong reference from the same typed inventory. Unsupported kinds cannot be acquired. Slab removal uses a live stable slot. Nonzero references and pin counts precede subtraction. | Wrong owner, stale and retired handles, quota and close sequences in USER-A1–A3, USER-D7 and QA-A1. |
| Capability rows and lineage indexing | A page is appended only after directory and node capacity checks. The issued node index fits u32 and excludes NIL. Links are private, trees are traversed iteratively, tickets never wrap and a page lives until its last indexed node is detached. Revocation visits live slots after synchronous invalidation. | USER-E2, E3 and F7 exercise reuse, closed issuers, generations and revocation. |
| Budget, bitmap, allocation rows and table ownership | Checked debit precedes commit. A charge owns its refund and child excess is monotone. Each eligible frame is removed once before table ownership is recorded. The ledger covers the full bitmap plane. Only exclusive leases return frames. A nonzero block width is fixed by the kernel. Row indices originate from a reservation or lookup and remain valid until trim. | MEM-B1–B3, USER-E1–E3, E9 and USER-F5. CPU time has separate nonrefundable consumption, bounded 17-level staging and checked elapsed time in E5. |
| VM region pages, pins, sealing and aliases | Check nonzero aligned extents, offset plus length against backing, and virtual end below the canonical limit. These bounds cover page multiplication, frame indices and label bytes. Seal preflight and commit share exclusive access. Each installed mapping holds a pin and one alias per page. Removing a known region consumes that pin once. | MEM-C1–C4, USER-D9 and F7. Invalid rights, overflow, W+X and stale revocation return errors. |
| Undo leaf, permission and map changes, final VM drop | Translation::replace promises unchanged state on failure and infallible reverse replacements without intervening operations. Empty row capacity is retained until undo completes. The x86 BSP serializes updates, invalidates before reuse and has exclusive use of its scratch window. Final teardown requires the known live leaves to be removable. | MEM-C3 fails the second operation of each kind. USER-F6 and E4 inject machine failures. A second failure violating the rollback contract is fatal. |
| Suspended launch, close and fault reply | Snapshot at most eight segments. Bound segment end by the aligned bootstrap address before rounding. Construction owns unpublished reservations, marks the potential switch before attempting it, restores the known parent root before retiring the child, and publishes only on success. Reserved replies and child grants have exclusive owners. A guessed outstanding reservation cannot be closed by the supervisor. | USER-E4, E9, F6 and C5. Bad stack, alias, partial construction, revoked entry, exhausted fault path and duplicate starts are covered. |
| x86 tables, copy and root restoration | Parent and child root identifiers are kernel constants. Three upper levels and a 9-bit leaf index bound walks. Non-root pages are aligned, tracked and owned. The reserved zero slot and pinned copy leaf must be restored before leaving the exclusive operation. An invalid requested mapping or noncanonical span fails before write. | USER-E1, D4, F7 and MEM-C4. Invalid copies return faults. Loss of a known-good root or original mapping is fatal. |
| Entry, trace and lab checks | Frame layout assertions run at compile time. Frame::valid bounds stack and PC before SP minus one. Return checks include selectors, flags and actual user permissions. Trace uses bounded operation buckets, decoded error tags, saturation and a zero-capacity guard. The lab heartbeat reads four words from 32 kernel-owned bytes. | USER-C1, C5, D3, F5 and OPS-A1. USER-F11 reuses the exact injected OPS-A4 panic contract and bare string exclusion. |

## Limits

The inventory is a source review alarm. It cannot detect every macro expansion, implicit index, arithmetic expression, borrow violation, dependency or assembly failure. The tests cover host models and single-core synthetic guests. They do not prove hardware fault tolerance or SMP serialization. Revisit the rollback and exclusivity assumptions before concurrent execution. The lab panic emits a sanitized basename, source line, fixed reason, build and run identifiers. It never formats panic arguments. Bare output excludes the detailed record.

## USER-G6 indexed storage

The index requires positive compile-time block width and key count. Only
kernel code chooses these parameters. Row access and removal require a
live internal index link. User handles must pass owner, slot and generation
checks before the kernel follows such links. The index detaches every key
before freeing the row. Retirement keeps the original authorities until
the issuer cleanup queue drains.

A region acquires its object pin before publishing leaves. Mapping rollback
removes exactly the installed prefix. Unmap retains the complete alias
record and pin while the HAL may need to restore a prefix. A missing live
mapping or failed restore indicates broken kernel bookkeeping. Continue
to fail closed in that case. Sparse blocks, cross-root revocation, failed
unmap and rollback tests cover those transitions. The additional inline
scale tests run only under the host test configuration.

IPC-B1 cross-root delivery starts under the exclusive dispatcher with the
sender or receiver's root active and live. Failure to activate the other
root or to copy a payload is recoverable. Recheck the active root even
after a failed switch. An inability to reinstall the original live root
means the HAL broke its invariant. Halt before replying or resuming a
thread in another address space. The fake in kernel/core/tests/ipc.rs
injects a failure after changing the active root.

IPC-B4 adds 19 inventory entries inside two host-only tests in
`sched/quota.rs` and `syscall/ipc/inheritance.rs`. They construct fixed
quota fixtures, check parent debits and exercise the chain limit. No new
explicit fail-stop site runs in guest code.
