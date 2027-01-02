# stardust-ipc · bounded shared rings

The Ring 3 library in `lib/ipc` uses one producer and one consumer per
direction. Set up a fresh zeroed mapping and agree on a sequence outside
the ring. Each process holds a private cursor. On restart use new storage,
a new endpoint generation and new events. A hostile participant can corrupt
its stream or stop making progress. Treat packets as untrusted input.

The first two 64-byte lines hold producer and consumer positions plus
requests for space and data. A slot holds a sequence, a length and up to
1,500 bytes, in little-endian eight-byte words. Sixty-four slots and the
control area fit in 24 pages. All accesses use aligned atomic u64s. Data
publication and credit return order slot accesses before the index update.
Sequentially consistent indices and arming operations order the recheck
against the peer's notification decision. Only the local cursor addresses
slots. Sequence, bounded advancement and length checks precede use.
A consumer copies a packet once and returns credit after the copy. The
private copy may still contain arbitrary bytes. Validate the protocol
against that copy alone.

Publish a whole batch at once. On Full, arm the requested credit count and
recheck capacity. On Empty, arm for data and recheck availability. Sleep
only if the recheck still requires waiting. Signal once when claiming the
peer's armed request. A consumer waits to signal until enough slots have
been released for the requested batch. Events latch across entry to
WaitMany. Consume the event bit, rearm the registration and recheck the
ring. Keep the original absolute deadline. Last writer loss wakes the
waiter. The lab fails on peer loss. Supervisors must discard the old
generation before restarting a real service. No busy polling on the BSP.

## Verification on 2027-01-01

`cargo xtask test-boot --arch x86_64 --case IPC-C2` runs two Q35 TCG
processes. One endpoint handles startup and final counters. Directional
events notify readers and writers. Sixteen batches measure from the
producer timestamp before publication attempts through validation of
the last packet, including any backpressure. With 16 samples nearest-rank
p99 is the maximum. These observations are functional evidence only.

| Packets per batch | Bytes each | Data signals | Credit signals | p99 ns |
| ---: | ---: | ---: | ---: | ---: |
| 1 | 64 | 2 | 0 | 1727317 |
| 64 | 1500 | 16 | 13 | 12950927 |

The 2027-01-02 M3 rerun used the same 16 batches and kernel build
`820e43c19e305b66` with size-optimized lab init. Run IDs are relative to
`out/runs/IPC-C2/`. Host scheduling can affect these short samples.

| Packets per batch | Bytes each | Data signals | Credit signals | p99 ns | Run |
| ---: | ---: | ---: | ---: | ---: | --- |
| 1 | 64 | 1 | 0 | 2416449 | 20270102T144717Z-45376-5f566e6d |
| 64 | 1500 | 16 | 12 | 4084500 | 20270102T144727Z-45376-1c6acf93 |

The 64-slot case permits at most 15 credit signals between 16 batches.
Host tests check thresholds 1 through 64, wraparound, unread data,
malformed indices, hostile mutation and 54 orderings of a single
arm/recheck/wait against publication, notification and peer death.
The model covers one transition. It does not model SMP memory reordering.
The core test multiplexes two doorbells and a synthetic interrupt.


## Withdrawing access

The shared-word subscription uses the live CPU mapping as its authority.
It cannot turn a numeric address or an old VMO generation into a grant.
A transfer holds its own issuer snapshot even while waiting for a receiver.
CapRevoke marks the subtree under exclusive access. The VM calls the DMA
fence hook before releasing any leaf or backing reference. It removes
mappings indexed by the address-space or VMO issuer, including transferred
descendants. Queued offers and event holds are matched against the same
marked lineage before slots are released. A removed mapping can no longer
satisfy a futex wake. The next dispatch drains cancellations before returning
to Ring 3. Sibling mappings keep their own charges and remain usable.

The current BSP assigns no devices. The DMA hook is an ordering point only.
Device assignment requires a synchronous quiesce and translation fence or
quarantine of the backing frames. A successful CPU revoke alone cannot
authorize reuse by a DMA-capable device.

