# stardust-ipc recovery and timing

## What each benchmark measures

Use `cargo xtask test-boot --arch x86_64 --case IPC-C6` for restart measurements. Substitute IPC-B1 for rendezvous, IPC-B5 for direct handoff or IPC-C2 for shared rings. These lab runs use one x86_64 Q35 CPU under QEMU TCG. Times include emulator and host scheduling effects. Physical cycle targets require hardware measurements.

| Case | Interval | Results |
| --- | --- | --- |
| IPC-B1 | Call trap to caller redispatch | Immediate and delayed replies below |
| IPC-B5 | User clock around a short call, including clock overhead | [Handoff and host comparison](ipc-handoff.md) |
| IPC-C2 | Publication attempt through final packet validation | [Shared ring batch timings](stardust-rings.md#verification-on-2027-01-01) |
| IPC-C6 | Supervisor stop trap through verification of the replacement's first reply | Restart distribution below |

### IPC-B1 on 2026-12-31

Kernel build `1c9dc80e37ec0da3`. Each row has 17 calls and 34 entries. The first sample is cold. The remaining 16 produce the warm median and maximum. Times are nanoseconds. The maximum excludes the cold sample.

| Order | Reply | Cold | Warm median | Warm maximum |
| --- | --- | ---: | ---: | ---: |
| AB | Immediate | 548527 | 77272 | 156244 |
| AB | Delayed | 254608 | 172509 | 315095 |
| BA | Delayed | 400542 | 185748 | 312313 |
| BA | Immediate | 94073 | 79659 | 239976 |

See `out/runs/IPC-B1/` runs `20261231T095731Z-33672-94cc0280` and `20261231T095742Z-33672-b1e893eb`, respectively.

### IPC-C6 on 2027-01-02

The supervisor and a second client use a replaceable service. Each round revokes a live branch, checks the surviving sibling alias, stops the server, reaps handles and starts a fresh generation. The clock stops at the supervisor's yield after checking the first reply. It includes client cleanup, admission, loading and startup. The 1,000 observations use nearest ranks 500, 950, 990 and 1000, in microseconds.

| Run under `out/runs/IPC-C6/` | Build | p50 | p95 | p99 | Max |
| --- | --- | ---: | ---: | ---: | ---: |
| 20270102T035406Z-43532-506801a0 | dc8997eadc2a798d | 4461 | 5114 | 5797 | 8163 |
| 20270102T143609Z-66192-cb5c93e1 | 815a7bc2f73d8db0 | 6498 | 8377 | 8827 | 15777 |
| 20270102T144630Z-71300-99ac0d12 | 820e43c19e305b66 | 6197 | 8616 | 9416 | 13871 |

The final row uses the size-optimized lab init shared with the two-process demonstration. The initial run set the timing baseline. Subsequent runs require p99 at most 23,188 µs (4 times baseline) and maximum at most 130,608 µs (16 times baseline). The larger margin for a single outlier allows host preemption. These are emulator regression thresholds. Seed `0x6c31` selects 333 kills before receipt, 328 before reply and 339 after reply. The initial run counted server announcements. The final gate also checks the client's transaction at each stop.

IPC-C6 keeps the CPU shares at half, quarter and quarter with a 240-second lab window. In the earlier 200 ms window the completion reserve correctly rejected clock reads and supervisor stops during calls. IPC-B4 separately exercises exhaustion with a 20 ms period. The stress run checks every resource ledger against its warm baseline. A receiver may have parked again by the sampling point. Each outstanding queue charge must match a live receiver. Final teardown checks all banks, physical frames and metadata.

## Grant tree

* Init holds the process manager, its own address space and budget, template handles, and two separate service budgets. The fixture explicitly grants a delegable read-only data VMO and a read-only view of sealed code to init.
* Init gives the server RECEIVE on its private endpoint, CALL on a return channel, local MAP authority, SELF_WAIT and a read-only template view. A transferred data handle permits READ, MAP and GRANT for the queued move. Its sibling permits READ and MAP. Revoking their common data object's selected branch leaves the sibling intact.
* The second client receives SELF_WAIT, its private command endpoint and a fresh CALL handle for each generation. Application clients receive only the named service access the supervisor authorizes. No implicit code factory, debug, raw network, disk or vault handles accompany startup.
* Cross-CPU interleavings require the SMP-A3 and SMP-B4 gates. The current tests interleave operations at BSP dispatch boundaries.

## IPC-C5 demonstration

Run `cargo xtask test-boot --arch x86_64 --case IPC-C5`. Init owns one explicit lab log handle and closes it after a single message. It launches a child with SELF_WAIT, a receive endpoint, a return channel and MAP on the child's own space. The child receives a zero-filled VMO with READ, MAP and GRANT. It cannot map the page writable. Using its VMO handle for DeviceControl returns Denied. The lab checks that the child holds no device, DMA, logger or code factory capability. This checks authority before driver support. No disk is accessed.

The child reads the zero word through a futex comparison. Init observes a queued transfer through WaitMany, then revokes the data grant. The child checks cancellation, a stale handle, failed remap and loss of futex access. The HAL independently observes the page table before and after revocation. A subsequent request triggers a service page fault before reply. Init observes PeerGone, consumes the fault token, checks the stale endpoint after replacement and completes a fresh call. The final marker follows teardown and checks on frame counts, metadata occupancy and resource budgets.

The harness requires the log, both independent denial records and the recovery marker in order, with matching build and run IDs. The omission test removes each record in turn and rejects altered denials.
