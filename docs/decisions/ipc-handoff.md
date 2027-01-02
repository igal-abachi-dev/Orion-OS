# IPC-B5 · stardust-ipc direct handoff

## Decision

On the single BSP, a call or reply may suggest the next thread once. The normal
dispatch path drains completions, checks deadlines and validates the live loan
before selection. The shortcut needs the exact ready thread generation, an
eligible spending context and no ready competitor. A committed reply can
suggest the caller after the loan has ended. Any ambiguity uses ordinary
selection. The shortcut changes neither IPC authorization nor time accounting.
Adding affinity or another CPU will require checking CPU eligibility before
taking a hint. Until then every thread belongs to the BSP.

See [rendezvous, ring and recovery timings](ipc-recovery.md) for the other measurement intervals.

## Guest baseline, 2026-12-31

Run `cargo xtask test-boot --arch x86_64 --case IPC-B5`. Q35 x86_64, one
TCG CPU, synthetic firmware environment, image 86aa2a0432c11e67. Guest
ClockRead measures the 32-byte round trip across both user programs, including
clock-call overhead. B1 measures a different interval inside the kernel.
Each order uses eight warm-ups per mode, then 64 individual measurements
and a 64-call saturated batch. Nearest ranks 32, 61 and 64. All times are ns.

| Order | Mode | p50 | p95 | p99 | Batch of 64 | Billed CPU per call |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| AB | reference | 129831 | 199467 | 370353 | 7150882 | 132570 |
| AB | direct | 131132 | 206298 | 238376 | 7571843 | 136869 |
| BA | direct | 129735 | 169116 | 408326 | 7423936 | 132923 |
| BA | reference | 132284 | 138751 | 330036 | 7427004 | 133387 |

Evidence lives in `out/runs/IPC-B5/` under 20261231T095343Z-73012-3760e79e
and 20261231T095401Z-73012-16a610a1. Each mode saw 256 inter-process
switches, 385 user entry/exit pairs including clock probes, zero idle sleeps,
and 0 or 256 direct selections respectively. The CPU column is the change in
summed scheduler charges divided by 128. It includes measurement overhead
and excludes idle time and portions of kernel dispatch outside billed turns.
The results establish working handoff. Variation across orders precludes a
speedup claim.

## Host comparison

Run `cargo test --locked --target-dir target/host-tests -p quartz-core --test ipc ipc_b5 -- --nocapture --test-threads=1`.
See `out/evidence/review/IPC-B5-host.txt` for Windows debug-build Instant
percentiles in ns, in ABBA order. The model compares thread choices, slices,
remaining credit, badges and payloads. Counts include eight warm-ups and 64
samples. A restart after one tick models interruption.

The following host debug timings use nanoseconds. Each cell gives p50 / p95 / p99 for one pass. The host model omits hardware privilege transitions.

| Case | Reference A1 | Direct B1 | Direct B2 | Reference A2 |
| --- | ---: | ---: | ---: | ---: |
| same | 17100 / 23900 / 48000 | 17400 / 20800 / 157700 | 17400 / 18000 / 30000 | 17300 / 19600 / 30000 |
| cross | 16500 / 17100 / 29500 | 16900 / 17300 / 27400 | 17000 / 17700 / 24100 | 16800 / 19600 / 29900 |
| interrupted | 21700 / 22200 / 32700 | 22200 / 25200 / 125400 | 22300 / 22700 / 26300 | 22100 / 23300 / 26300 |
| nested | 38000 / 43900 / 72800 | 38500 / 42600 / 49100 | 38400 / 41600 / 48300 | 37800 / 42200 / 50100 |

| Case | Thread switches | Domain changes | Current IBPB if available | Hypothetical IBPB |
| --- | ---: | ---: | ---: | ---: |
| Two threads, one process | 144 | 0 | 288 | 144 |
| Two processes | 144 | 144 | 288 | 288 |
| Interrupted | 144 | 144 | 432 | 360 |
| Nested | 288 | 288 | 576 | 576 |

The empty-ring prototype compares separate event signal and wait with one
exclusive dispatch covering both. Publication before registration, between
separate operations and after parking produces exactly one completion.
Host median for each was 1800 ns. Neither path measures a physical privilege
transition. Keep separate calls and avoid a new ABI until hardware tests
establish a benefit. Single-core clients sleep when idle.

## Security and release thresholds

* Require identical differential traces, successful completions, exactly 256
  guest domain switches per mode, no shortcut in reference mode and at least
  one in direct mode. Extra timer entries may increase the pair count.
* Before scaling drivers, repeat both orders on the same setup. Investigate
  a greater than 20% regression in median, p95, CPU per call or batch time
  reproduced across three paired runs. Inspect p99 and unexpected idle wakes
  separately. TCG timing is diagnostic only. The warm 5900X goal below
  2,000 cycles remains unverified.
* TCG reported policy mask zero. No IBPB ran, no physical CPU microcode
  revision was qualified, and barrier cost is unknown. Keep the existing
  entry and exit policy on supporting CPUs. The hypothetical counts retain
  every entry barrier and count exit barriers only on domain changes.
  Treat host/guest and unrelated guests as distinct trust domains. Retain
  conservative protection for unknown transitions.
* Qualify actual Intel and AMD processor model, stepping, microcode, SMT,
  eIBRS, BHI and return-stack protections before relaxing any barrier.
  Record enabled controls and separate cycles for barriers, eager vector
  save/restore and full calls on each machine. Retain eager XSAVE. Defer
  XSAVEOPT and XSAVEC until per-CPU feature, format, initialization and
  cross-domain isolation checks pass. Lazy vector state remains prohibited.
