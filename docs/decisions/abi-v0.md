# Quartz ABI v0

The registry in `os-abi/src/lib.rs` fixes syscall numbers 0–31 and rights
bits 0–11 from the plan. No global flag bits are assigned. Numeric object
kinds use explicit wire codes for ObjectQuery. A mask defines the maximum valid rights for its kind.
Holding an integer or constructing a mask confers no authority. Each use
requires a caller-local live handle. Reply tokens cannot be delegated.

Status is an unsigned 64-bit word. Zero means success. Values 1 through 9
mean Denied, Stale, Invalid, Busy, Quota, Timeout, Cancelled, PeerGone and
Unsupported in order. Reserved flags and invalid encodings fail with Invalid.
Unknown operations and absent handlers return Unsupported. New incompatible
layouts require a major version change. Never reuse a retired operation.

## Reservations after VmoSeal

The remaining reservations designate names and numbers only. These entries are deliberately
absent from the callable registry. Until each implementation has a reviewed
argument layout, authority contract and feature negotiation, an invocation
returns Unsupported before any handler runs. No startup grants change.

| Number | Reserved operation | Intended use |
| --- | --- | --- |
| 65 | `BudgetCreate` | Resource and scheduling policy |
| 66 | `BudgetQuery` | Resource and scheduling policy |
| 67 | `AddressSpaceCreate` | Resource and scheduling policy |
| 68 | `ThreadSetPriority` | Resource and scheduling policy |
| 69 | `CpuQuotaSet` | Resource and scheduling policy |
| 71 | `VmoResize` | VMO lifetime |
| 72 | `VmoDecommit` | VMO lifetime |
| 73 | `ThreadSuspend` | Authorized debugging |
| 74 | `ThreadReadRegisters` | Authorized debugging |
| 75 | `IpcSend` | One-way delivery |
| 76 | `VcpuCreate` | Virtualization |
| 77 | `VcpuRun` | Virtualization |
| 78 | `VcpuReadState` | Virtualization |
| 79 | `VcpuWriteState` | Virtualization |
| 80 | `VcpuInjectInterrupt` | Virtualization |
| 88–90 | `PagerCreate`, `VmoCreatePaged`, `PagerSupply` | File pager |
| 91 | `VmoRestrict` | Irreversible restrictions |

## Scheduling extensions (IPC-A2)

Operation 87 ThreadYield is callable. Six zero inputs yield the calling
thread to the ready queue tail. Return zero with cleared outputs on the
next dispatch. Nonzero inputs are Invalid. There is no target handle,
priority change or budget refund. A sole eligible caller may run again.

ThreadCreate word four bit 32 (PRIVATE_CONTEXT) selects an explicit
stack top and TLS base in words five and six. For the initial supervised
child those values remain 0x60000000 and 0x801000. Zero words without
the flag preserve that initial context. Additional threads use the
following local profile.

### Local workers (USER-G9)

The local worker path accepts ThreadCreate only with an explicit
non-delegatable MANAGE handle for this process, its bound runtime entry,
a user argument, PRIVATE_CONTEXT alone, and one matching pair from
ThreadLayout. The G9 fixture explicitly grants this handle. Bare init
receives none. A layout index i in 1–7 selects stack top
0x70000000 − i × 0x20000 and TLS base 0x900000 + i × 0x4000. The stack
grows down for 16 pages. TLS and a private runtime heap occupy one page
each. Unmapped guards surround both ranges. All pages are zeroed RW/NX.
These are separate allocations within one shared address space. Siblings
can access the same mappings and share handles, budget and CPU quota.

The new thread starts suspended and gets a separate register and extended
state image. ThreadStart needs MANAGE on its returned thread handle, five
zero words and a live executable entry. It queues the worker once. A second
start is Busy while live and Stale after reap. Closing a suspended thread's
only handle cancels construction. Closing a running thread's handle leaves
it running. Normal thread exit releases its context. The last started
thread also abandons pending workers and tears down the process.
An unhandled fault stops every sibling before retiring the address space.
Other processes retain their own mappings, grants and scheduling state.
The BSP registry caps each paying budget at 16 of its 32 slots,
including suspended workers and any other processes billed to that budget.
Individual budgets may impose smaller limits. The trusted init payer gets
one dedicated slot, occupied by init from admission. Ordinary work cannot
consume that slot even when init is absent.

68 remains reserved. Its proposed ThreadSetPriority request takes the
thread handle, record address and byte count. Snapshot five little-endian
u64 fields (version 1, size 40, band, weight, CPU mask). Require MANAGE on
the target and its admission ceiling. Bands 0–3 are ordinary, display,
audio and input. Each elevated reservation is limited to a quarter of its
period. Weight 1–256 is a future hint, never permission to raise priority.
Only mask 1 is valid on this BSP. Require online compatible CPUs before
migration. Revalidate authority before activation.

## Pre-scheduler validation (USER-E10)

In the prototype register ABI every unused input must be zero. This
tightens earlier handlers that ignored nonzero words. Implemented calls
return Invalid before authority lookup and leave outputs clear. Absent
handlers return Unsupported regardless of arguments. The lab-only first
ClockRead selector probe is an entry test and provides no clock service.

Status 16 (NotReady) is for new retryable register operations.
Existing v0 TaskWait keeps Busy, and the v0 SysResult wire record still
accepts only 0–9. Runtime calls now return CallError with Known(Error)
or Other(raw) for an unrecognized nonzero u64. Neither implies retry.

| Operation | Required local authority |
| --- | --- |
| CapClose / CapDerive / CapRevoke | Live local handle / DERIVE plus requested subset / REVOKE |
| ObjectQuery / CapGrant | Published local handle / endpoint CALL and GRANT plus requested subset on each moved handle |
| VmoCreate / VmoSeal | Bound budget MANAGE / CodeFactory MANAGE and source rights listed below |
| VmMap / VmProtect / VmUnmap | MAP on both objects, authorized access for map or protect, exact original extent for protect or unmap |
| ProcCreateEmpty | Manager MANAGE and bound budget MANAGE |
| ProcLoad | Process MANAGE, authorized template VMOs with MAP and requested rights, GRANT and DERIVE for each named offer |
| ThreadCreate / ThreadStart | Process MANAGE / thread MANAGE |
| TaskStop / TaskWait / FaultReply | MANAGE / WAIT plus MANAGE to obtain a fault token / single-use CALL |
| ThreadExit / DebugLog | Calling thread only / explicit WRITE in lab-log only |

Ordinary callers cannot request executable creation. The trusted initial
image loader seals its staging objects after removing the write mapping.
The lab boot package is bound to the kernel by a digest. Authenticating the
kernel itself remains a TRUST gate. New untrusted data requires explicit factory authority to become code. Recheck sealing on both map
and protect, independent of the handle ceiling.

<a id="m3-proposal-pending-abi-review"></a>
### IPC-B1 endpoint profile 1

EndpointCreate (4) takes 1 followed by five zero words. It allocates an
endpoint against the creator's budget and returns a local issuer with
CALL, RECEIVE, GRANT, DERIVE and REVOKE. A trusted issuer gives each
client only a badged CALL handle and the server a RECEIVE handle. Never
grant an unbadged DERIVE issuer to an untrusted client. The kernel
obtains the badge from the caller's handle, with zero for no badge.

IpcCall (5), IpcRecv (6), IpcReply (7) and IpcReplyRecv (81) use
endpoint or reply token, absolute monotonic deadline in ns, and four
inline words. Short receive requires four zeros. Zero polls, so a call
that must wait for a reply times out without delivery. Pure reply uses
zero. Decode all ones first as untimed short. Short finite deadlines lie
below 2^63. For medium messages set bit 63 on a finite deadline less
than 2^63−1. Unsupported ranges fail before entering the kernel.

A successful receive returns four words followed by badge and a single-use
reply token. The token's low slot word has bit 31 set, outside the CSpace
range. The remaining 63 bits encode an increasing serial with nonzero
generation. Exhaustion returns Quota without wrapping. The token binds the
exact receiving thread generation, live receive handle, caller and
transaction. No derivation, grant or redirection is allowed. A pure reply
returns six zeros. Calls return four words and two zeros.

A combined reply consumes the token at commit, then starts the next receive
on the bound endpoint. A failure after commit sets bit 63 of the status
word with the receive error in the remaining bits. The runtime exposes
AfterReply(raw). This includes a subsequent timeout, cancellation or
reservation failure. Never resend a committed reply. Before commit an error
has no such bit. All six result words are zero on every error. A timed-out
client must still allow for possible service side effects.

The medium descriptor address replaces the first inline word and the
other three words must be zero. The aligned page must be inside the
current thread's private loader-owned stack outside VmMap's arena. Keep
the stack alive while blocked. Recheck the saved destination mapping,
reject same-frame delivery and restore the active root even on failure.
The 16-byte little-endian header has four u16 fields (version 1, offset,
length, capacity) followed by eight zero bytes. Offset is at least 16
and both extents fit the page. Length and capacity are each at most
1024. Receive supplies zero length. Pure reply supplies zero capacity.
Combined reply snapshots the outgoing bytes before reusing the buffer.
Only declared bytes are read, once, into a precharged per-thread slot.
The first result word gives delivered length, with unused words and the
remainder of the declared output capacity zeroed. An incompatible format
or oversized sender fails alone. The same receive can accept the next
queued request. WaitSetControl accepts a RECEIVE endpoint with mask 1.
Readiness observes pending calls without consuming them or losing a
simultaneous event notification. The original v0 wire records below
remain distinct.

### IPC-B4 · Priority and CPU time

The BSP reconstructs wait dependencies under exclusive access before each
selection. A unique receiver must be the sole started thread of the sole
receiving process. Shared endpoints become definite at delivery or when
receiver ownership changes. A cycle returns Busy. A fifth dependency
returns Quota. If an edge becomes definite after enqueue, the newest
offending call fails before dispatch. A failed committed call still requires
the reconciliation rules in IPC-B3.

Only accepted requests propagate funding to another hop. A pending
request can boost its definite receiver until delivery. It cannot fund an
unrelated downstream call. The original donor's admitted band and quota
travel together, even through a higher-priority intermediary. Accepted work
takes precedence over pending boosts, then band and oldest request decide.
The normal fairness slot still applies. The next selection reconstructs
funding from live calls after timeout, reply, death or revocation.

The BSP reserves 1 ms for the first process and 0.5 ms for each other
process inside their admitted 50/25/25 percent shares. These partitions
refill separately in the same fixed windows, respect ancestor caps, and
cannot be donated. On donor exhaustion a server can finish only the selected
transaction on reserve time. Reply-and-receive reports AfterReply(Quota)
if the reply committed and a new receive cannot be started. With no reserve
left, the kernel cancels the selected call once and rejects late replies.

The regular BSP period is 20 ms. The two IPC-B1 timing orders use a 2 s
measurement window to keep the 34 paired calls inside one admission window
under TCG. Grant, cancellation and three-party cycle tests use 200 ms. IPC-B4 uses the
regular 20 ms period for the separate exhaustion and stale-reply test.
Deterministic host tests force exhaustion at the reply boundary and check
actual debits. A matching deadline stays fixed across a wake operation.
Accounting advances through any deferred debit before eligibility checks.

### IPC-B3 · Cancellation and peer loss

Each queued call owns a unique transaction serial. Until delivery it
retains its offers and remains cancellable without transferring ownership.
Delivery commits the grant and binds the serial to the receiving thread as
its one-shot reply token. The first cancellation marks the row unavailable
for matching and replies. Draining consumes it once, releases queue charges
and wakes the surviving caller. Caller death removes the row directly.
Successful reply consumes the row at commit. A late reply cannot reach a
new call, even if it uses the same thread, handle and stack page.

Timeout, cancellation or peer loss alone cannot establish whether a
mutation took effect. For inline mutations the optional `orion_rt::mutation`
helper sends a fresh nonzero service request ID in word zero and checks the
echo. It returns the ID on an unconfirmed outcome without retrying. Query
that ID within the same authenticated service session. Service-side durable
completion records and protocol-specific retry rules belong to BUS-A1.
The ID carries no authority and is separate from the kernel reply token.

An armed endpoint registration reports flag 4 once per registration
generation when no CALL handle survives. Rearming does not repeat this
edge. A move installs its new handle before closing the old one under
exclusive access. Revocation of the monitored handle itself takes
precedence and reports flag 2. Direct receives still return PeerGone
while there are no clients. Event-source level checks are unchanged.

### IPC-B2 · stardust-ipc grants and object metadata

ObjectQuery (84) takes a caller-local handle followed by five zeros. It
returns a stable kind, effective rights, readable VMO length in bytes and
zero. Other extents are zero. Sealing removes WRITE from reported and
transferable rights. Unpublished fault replies return Stale. No object
address, budget totals, badge or internal identity is disclosed.

| Code | Kind | Code | Kind | Code | Kind |
| --- | --- | --- | --- | --- | --- |
| 1 | VMO | 6 | Wait set | 11 | Device |
| 2 | Address space | 7 | Process | 12 | DMA |
| 3 | Endpoint | 8 | Thread | 13 | Debug |
| 4 | Fault reply | 9 | Budget | 14 | Clock |
| 5 | Event | 10 | IRQ | 15 | Code factory |

CapGrant (1) is a synchronous endpoint call requiring one or two moves.
IpcCall, IpcRecv, IpcReply and IpcReplyRecv also support the version 2
medium page. Bytes 8 and 9 give outgoing count and incoming slot capacity
respectively, each from 0 to 2. Bytes 10–15 are zero. Payload offset is
at least 48. Each used descriptor at 16 and 32 is a pair of little-endian
u64 words giving a distinct local source handle and a nonempty rights
subset. A pure receive sends none. A pure reply accepts none. The receiver
consents to a count, never to a sender-selected slot. Return words are
length, moved count, two new local handles, badge and token. Unused words
are zero. The version 1 decoder still requires zeros for both counts.

The dispatcher snapshots descriptors once, holds their issuer and object
while queued and rechecks them under the dispatcher lock. Each move
requires GRANT, preserves any badge and keeps parent revocation effective.
Only endpoints, events and VMOs are eligible. VmoCreate and EventCreate
do not issue GRANT. Those moves need explicit provisioning. Same-process
moves and moving the rendezvous handle itself are rejected. Reserve
receiver slots against its budget before copying. If either reservation
or the copy fails, release provisional slots and keep both sources.
Once delivered, timeout or peer death cannot restore sender ownership.

## Register contract

x86-64 uses RAX for the operation and status. RDI, RSI, RDX, R10, R8, R9
carry the arguments. The first four argument registers carry output words.
RCX, R11, flags and argument registers are clobbered. AArch64 uses X8 for
the operation, X0-X5 for arguments, X0 for status and X1-X4 for results.
X0-X5, X8 and NZCV are clobbered. Endpoint profile 1 uses all six
x86-64 argument registers for results, with R8 and R9 for badge and
reply. The planned Arm profile uses X1-X6 and also clobbers X6.
Arm execution has no guest implementation yet. Unused outputs must be zero.
IPC takes endpoint, control and four inline words. Calls, receives and
waits are cancellation points. Never implicitly restart a committed call.

## Wire pages

All fields are little-endian. The 16-byte prefix holds major and minor
version (u16 each), total size (u32), then features (u64). Accept exactly
0.0 and zero features. Unused entries and padding must be zero. The two
page records each occupy one aligned 4096-byte page. SysResult stores a
register snapshot with this prefix for transport outside registers.
A CapId stores a zero-based u32 slot below a nonzero u32 generation.
Retire exhausted slots. Wire decoders validate shape. The receiver checks
local handle generation, ownership, consent and object-specific rights at
use. The bootstrap passes only explicitly granted handles. IPC deadlines
are absolute monotonic nanoseconds. The transfer limit is two.

## Initial user operations

The six argument words are in register order. Unused output words are
cleared, including on error. Unsupported calls return before argument
decoding. Successful creation and derivation return a handle in word one.

| Operation | Input words |
| --- | --- |
| CapClose, CapRevoke | local handle |
| CapDerive | parent, requested rights, badge (zero inherits) |
| VmoCreate | budget, page-aligned byte count |
| VmoSeal (extension 64) | code factory, source VMO, zero, zero, zero, zero |
| VmMap | address space, VMO, base, byte offset, length, access |
| VmProtect | address space, VMO, base, zero, length, access |
| VmUnmap | address space, VMO, base, zero, length, zero |
| DebugLog | debug grant, address, length |

Access encodings are 1 (R), 3 (RW) and 5 (RX). Protection and unmap
require an exact mapping extent. The initial Q35 process has a separate
user mapping window from 0x03000000 up to 0x40000000 exclusive (976 MiB). The entire checked extent must fit.
The lab-log build grants one message of 1–64 ASCII letters, digits and
spaces to init. The default build issues no debug grant.

## Code authority extension (USER-D9)

Operations 32–63 remain reserved. Older kernels return Unsupported for
64. The wire pages, rights bits and original syscall numbers are unchanged.
The v0 prototype previously granted EXECUTE on ordinary creation. This
hardening deliberately removes that authority. An application needing
generated code must fail closed if sealing is unavailable.

VmoSeal requires a local CodeFactory with MANAGE and a local VMO with
MANAGE, DERIVE, MAP and READ. The factory cannot be delegated. Neither
init nor its children receive one by default. Only the trusted loader
can seal its own private staging objects without this syscall. It first
removes its writable staging mapping.

The entire VMO must have no writable CPU or DMA aliases. Success returns
a local READ | MAP | EXECUTE descendant of the VMO. Revoking its source
invalidates the new handle and mappings. Closing the factory prevents
future seals through that handle. It does not revoke issued handles.
Once sealed the object cannot be written again, including by earlier
handles or a downgraded mapping, even after all RX mappings disappear.
Repeated sealing returns Busy. A failed seal leaves permissions unchanged.

## Suspended process construction

On x86 the initial user registers RDI and RSI point to a read-only
bootstrap page and a private writable TLS page. RDX selects the lab
scenario. It conveys no authority. When launching the manager the last
explicit handle is its construction authority. The optional lab debug
grant follows the budget and address-space handles.

Operation 16 (ProcCreate) is permanently retired under USER-G8. Its number
remains recognizable for diagnostics and dispatch returns Unsupported.
Launch uses operations 82 and 83.

The host converts the child ELF into a fixed package with magic QZSEG001,
entry PC and three triples of address, memory length and file length.
Numbers are little-endian u64. Concatenated initializers follow in RX, R
and private data order. The host pins a SHA-256 digest of the entire archive
after the 64-byte run field in the kernel's read-only segment. The kernel
checks this before parsing the only ELF in the archive, init.

The lab manager receives three sealed VMOs just before the construction
handle. Text has READ, MAP and EXECUTE. Both others have READ and MAP.
None permits writing, derivation, transfer or sealing. Boot binds the
complete 168-byte ProcLoad snapshot including layout, handle generations,
stack and SELF_WAIT. The separate single-page synthetic fixture has one RX
grant instead. Bare init receives no archive, handles or IPC page.

ThreadCreate takes a suspended process, the validated entry PC, a
user argument and the supervision flag described below.
ThreadStart returns once the new thread is admitted. The supervisor remains runnable and can query TaskWait or issue TaskStop.
The child is preemptible and has its own refilling quota under the common
CPU limit. Both threads pay for their syscall work.
Reuse of the same start handle returns Busy.

## Versioned process construction (USER-E4)

The existing v0 records and operations 17–18 remain unchanged.
67 (AddressSpaceCreate) stays reserved. This profile binds an empty private
space to its suspended process. Independent spaces need separate lifetime
and transfer policy. Neither extension accepts a raw space index.

* 82 ProcCreateEmpty takes manager, budget, major 1, required feature mask 1
  (typed startup), zero, zero. Require MANAGE on the root manager and its
  authorized budget. Keep this exact budget binding until the final reap.
  Return a process handle with WAIT and MANAGE. No thread, grants or
  mappings exist yet. MANAGE authorizes loading only this process's private space.
  TaskStop or closing the handle abandons construction.
* 83 ProcLoad takes that process with MANAGE, address, byte length, zero,
  zero, zero. Snapshot a little-endian sequence of aligned-width u64 fields.
  The first six words are major 1, total bytes, features 1, entry PC,
  initial stack top (0x60000000 in this profile), startup grant tag.
  Follow with one to eight 40-byte rows of VMO handle, destination address,
  object offset, mapped bytes, protection (1 R, 3 RW, 5 RX, 11 PRIVATE_DATA). Maximum 368 bytes.
  USER-G8 adds mode 11 for a sealed READ and MAP initializer. Copy the
  selected pages into fresh RW/NX storage billed to the process budget.
  Remove the temporary read mapping before launch. Retain both issuers
  for revocation of the new mapping. No source write right is needed
  or conferred. Earlier kernels reject the new mode as Denied.
  Reject incompatible versions or features as Unsupported, malformed sizes
  or stack as Invalid, unknown grant requests as Denied. Require disjoint
  page-aligned ranges below the bootstrap page, a covered RX entry and
  MAP, READ plus all requested rights. The VMO must belong to the same
  budget and executable objects must be sealed. Keep both authorities for
  synchronous revocation. Load commits once. Failure leaves an empty process
  for retry or close. ThreadCreate and ThreadStart require a loaded image.
  ThreadStart rechecks the executable entry after possible VMO revocation.
* The v1 read-only startup page begins with five little-endian u64 words
  (major 1, size 40, features 1, tag, handle), with zero tail. Tag zero
  means no grant and a zero handle. Tag 1 explicitly requests WAIT on the
  child's own process. No inherited handles or archive. The existing v0
  parser rejects this layout. Keep the guarded private stack and TLS.
  V1 gives the runtime a private zeroed heap page after TLS (0x802000),
  outside all supplied VMOs. No shared IPC page is implied.

### Named service launch (IPC-C4)

ProcCreateEmpty also accepts major 1 with features 3 (typed plus named)
on a supervisor's configured service budget. ProcLoad words four and five
then supply the pointer and count of one to four 24-byte rows. Word six
remains zero. Each little-endian row contains a unique name (2 SERVICE,
3 DATA, 4 AUX, 5 CONTROL), a source CapId and a nonempty rights mask.
The source must permit GRANT, DERIVE and all requested rights. Endpoint offers
allow CALL/RECEIVE, event offers WAIT/SIGNAL and VMO offers READ/MAP/WRITE.
Sealed VMOs forbid WRITE. A failed batch rolls back every staged grant.

IPC-C6 adds a local request in the named profile. A CONTROL row naming
the exact process being loaded with MANAGE and requesting only MAP
creates a fresh MAP handle for the child's own space. This uses the
same explicit construction authority as SELF_WAIT. It transfers no
supervisor address space. Dynamic VmMap charges the calling budget for
region storage, alias rows and page tables, including shared VMOs.
The image manifest stays at features 1. The startup page header becomes
(1, 72, 3, tag, handle) followed by four u64 handles in name order, with
zero for absence. The original v0 and 40-byte v1 forms remain distinct.
Retired ProcCreate (16) remains unsupported.

The two supervised slots use independent runtime budgets and CPU quotas.
The supervisor pays for the sealed template and its own management records
and handles. Shared template mappings follow the supervisor-owned VMO.
Each service pays for its private data and mappings, grants and
execution resources. TaskStop also accepts a supervisor's bound MANAGE
budget handle. It closes subtree admission before stopping live members,
cancels outstanding work and leaves siblings runnable. A repeated stop is
idempotent. Existing pin charges remain until their leases actually drop.
No physical device assignment is enabled in this profile.

## Task completion and fault supervision

ABI v0 keeps the registered operation numbers. The initial supervision
profile supports one child at a time, with two independent records in
the named service profile. ThreadCreate word three is a
user-selected argument (initial child RDX) and word four is zero or
SUPERVISE (1). Only the process manager with MANAGE may request supervision.
ThreadExit ends the calling thread with the low 32 bits of its first word.
TaskStop requires MANAGE on the target process or thread. It terminates a
suspended or running task or abandons a pending fault and preserves its cause.

Closing a management handle or losing the supervisor cancels any outstanding
child before the next scheduling decision. The child can close SELF_WAIT
and use the same local capability and VM operations as any other process.
The grant supplies no memory budget or mapping authority. Closing it twice
returns Stale and teardown drains only the remaining local handles.

TaskWait takes a process or thread handle with WAIT. While the child is
still suspended or running it returns Busy. Successful waits are repeatable.
The four result words are little-endian unsigned 64-bit register values.

| Word | Value |
| --- | --- |
| 1 | Exit code, 2^32 for stop, or 2^33 plus the exception vector |
| 2 | Fault address for a page fault, otherwise zero |
| 3 | Hardware fault error code, otherwise zero |
| 4 | One-use Reply handle for the supervising manager, otherwise zero |

A pending reply requires both WAIT and MANAGE to observe. FaultReply takes
that handle with CALL and disposition TERMINATE (0). It consumes the handle
before releasing the suspended task. Replays fail with Stale. Closing the
reply also terminates the child. The kernel terminates by default if no
supervisor was requested or the reply cannot be allocated within quota.
Reserve the reply and handle before dispatch at ThreadStart. The runnable
supervisor receives the token only on fault. Exit, failed dispatch and stop
release any unused reservation without allocating during fault handling.
The parent can close both task handles after waiting to release the record.

## IPC-A3 event and clock ABI

All calls reject nonzero spare inputs. Errors clear outputs. EventCreate (8)
and WaitSetCreate (85) take no inputs. They charge the current process and
return a local handle. The event grants WAIT, SIGNAL, DERIVE and REVOKE.
The set grants WAIT and MANAGE only. Neither introduces external authority.
EventSignal (9) takes an event, set mask and clear mask. Disjoint bit sets
coalesce under one lock. EventWait (10) takes an event, nonzero mask and
absolute monotonic deadline in ns. It atomically consumes and returns the
matching bits. Zero polls. A ready source wins over an expired deadline.
Timeout is final. No user counter access is approved.

WaitSetControl (86) takes set, operation, key, source, mask, generation.
Attach (1) requires generation zero and an event with WAIT. It returns
a fresh nonzero 32-bit generation. Rearm (2) and remove (3) require that
generation and zero source and mask. Duplicate keys are Busy. Reuse never
restores a generation. Exhaustion fails with Quota. Each registration
retains the object and a revocable issuer hold and costs one queued unit.
The BSP pool has 64 entries and each payer is capped at 16. The first
registration of each of 32 payers is reserved. Additional registrations
share the other 32 entries and all registrations consume quota. An event can
represent notifications from a future IRQ binding, endpoint, peer death
or VM adapter. These producers require their own authority checks.

WaitMany (70) takes set, capacity (1 or 2) and absolute deadline. Each
register pair contains the key followed by generation in bits 0–31 and
flags in bits 32–63 (ready 1, cancelled 2, peer gone 4). For endpoint
registrations peer loss is one-shot as defined in IPC-B3. Unused pairs are zero.
Delivery disarms that registration. Recheck source state before rearm.
This call never consumes source bits. Continue rotating after the last
result, leaving excess results armed. A revoked registration reports
cancellation once and cannot be rearmed. Close or remove releases it.
The BSP serializes registration, signal, revoke and dequeue. Revalidate
blocked operations before resuming. Keys never confer authority.

ClockRead (29) takes no inputs and returns current boot-relative ns.
At 0x803000 a private read-only, non-executable page contains two aligned
u64 values, sequence then timestamp. The sequence is odd while changing.
Refresh before user entry, at most one 1 ms quantum of scheduled user
time between refreshes, subject to interrupt delay. No freshness promise
during descheduling or suspend. Retry up to three times on a torn read,
then use ClockRead. Repeat or backward samples also fall back to ClockRead.
Use ClockRead directly for a fresh deadline. TSD stays
set on all returns. Recalibrate and republish before resume or migration
once either is supported.

An empty poll returns Timeout. The maximum u64 deadline is untimed.
Capacity outside 1–2 or a zero attach mask is Invalid. A mismatched or
removed generation is Stale. Signal needs SIGNAL. Waiting and attaching
a source need WAIT on that source. Set control requires MANAGE. The
last SIGNAL handle closing, including at producer teardown, gives
PeerGone after buffered bits drain (flag 4 for set results). Revoke
cancels even disarmed subscriptions and releases the source reference.
Set close cancels pending set waits and releases all registrations.
Successful WaitSetCreate discovers 70/85/86 together. Older dispatchers
return Unsupported. Successful zero-argument ClockRead discovers the
clock page. The lab-only selector probe remains a separate entry check.

## OPS-A5 lab diagnostics

Bit 12 is INSPECT on Debug only. It cannot combine with WRITE or MANAGE
and confers no suspend, memory or register access. The lab supervisor
binds a debug object to a budget subtree. A derived INSPECT lease permits
one snapshot at a time after a fresh caller-local lookup. Scope follows
budget ancestry. The receiver, task and wait handles are never serialized.
Opaque labels correlate a thread with its wait source within one boot.
No syscall, startup right or production snapshot path is added.


## IPC-C1 · Shared words

FutexWait (20) takes a four-byte-aligned address, zero-extended expected
u32, absolute ClockRead deadline in ns, flags, reserved owner and reserved
tail. FutexWake (21) takes an address and positive zero-extended u32 limit.
All unused words, flags and owner must be zero. Malformed arguments and
addresses outside live user mappings in the VM arena return Invalid.
No owner donation is negotiated. A read-only mapping permits waiting.
Wake requires a writable mapping. Executable mappings are ineligible.

The wait compares one little-endian word through checked user copy before
parking. Mismatch returns NotReady even with a zero deadline. A matching
expired wait returns Timeout. All ones means no deadline. Successful wait
returns zero and indicates a possible change only. Recheck the predicate.
Wake returns the number claimed, skipping expired or invalidated waiters.
The key is the full VMO identity including generation and byte offset,
independent of virtual address. Wake does not modify shared memory.

One slot in the fixed thread wait table is sufficient. A wait borrows the
live mapping's authority weakly. The region already pins the object and
its issuers. The waiter stores no capability or pointer and cannot extend
that lifetime. Its mapping serial is never reused. Removal, including
revocation and immediate remap, makes it ineligible synchronously and
returns Cancelled on the next drain before user execution. A wake already
claimed wins. Death removes the pending completion. On this BSP the
kernel serializes comparison and registration in one exclusive operation.
Before SMP, require an atomic shared-word load under the same queue lock
as wake, teardown and unmap, and forbid DMA writers without synchronization.

