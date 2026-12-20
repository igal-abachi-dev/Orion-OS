# x86 CPU isolation before scheduling

Quartz assumes hostile Ring 3 code, a trusted loader and a single active CPU.
A software compromise of Quartz can still bypass the capability boundary.
Cache, timing, transient execution, contention and physical attacks remain
residual risks. QEMU demonstrates instruction routing and control flow only.

| Control | Policy and fallback |
| --- | --- |
| User clocks and performance counters | Require CR4.TSD set and PCE clear before entry. Confirm readback. A user RDTSC must fault. Future clock services must account for timing exposure. |
| User addresses | Validate the active root and each effective mapping. Fence before the faultable copy, clear AC on trap entry, and restore it only for a valid interrupted operation. |
| Privilege transitions | Fence SWAPGS. Use PRED_CMD.IBPB on both transitions when leaf 7 subleaf 0 EDX bit 26 is present or AuthenticAMD advertises extended leaf 0x80000008 EBX bit 12. Execute VERW with a memory operand before returning to user code when bit 10 advertises MD_CLEAR. |
| Missing features | Skip unadvertised commands. Retain fences, page isolation, timer restrictions and software access validation. No assumption of equivalent coverage. Read the extended bit only on AMD after checking the maximum leaf. Other vendors retain the basic-leaf policy. |
| FP and SIMD | Keep CR0.TS and MP set until IPC-A1 saves and restores every enabled state class. |
| SMP and SMT | Leave secondary threads parked. Before SMP, qualify vendor and microcode combinations, check each CPU, review cross-thread predictor protection and return-stack behavior, and exclude unrelated domains from sibling threads until isolation is demonstrated. |

The [Intel CPUID and MSR reference](https://www.intel.com/content/www/us/en/developer/articles/technical/software-security-guidance/technical-documentation/cpuid-enumeration-and-architectural-msrs.html)
and [mitigation guidance](https://www.intel.com/content/www/us/en/developer/articles/technical/software-security-guidance/technical-documentation/speculative-execution-side-channel-mitigations.html)
describe the architectural controls. IBPB is a command, so Quartz checks
enumeration before writing it and does not attempt readback. LFENCE alone
cannot establish resistance on every microarchitecture.

The [AMD64 system programming manual, table 3-1](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/programmer-references/24593.pdf#page=128)
documents AMD's distinct predicate for the same command MSR. Select controls
from live CPUID on each executing CPU. Model names are test inputs only.
USER-F10 uses EPYC-Milan-v4 and EPYC-Turin-v2 with x2APIC explicitly
enabled for the Q35 timer, and GraniteRapids-v7. The unmodified Milan model
lacks x2APIC and stops before user entry. The three successful TCG profiles
reported mask 0. Only the host fixtures exercised positive IBPB selection.
Requalify real AMD and Intel processors, firmware and microcode before
deployment, including heterogeneous core combinations and resume.

USER-E7 records a lab mask (bit 0 for IBPB and bit 1 for MD_CLEAR) and
guest TSC ticks for 64 pairs of the transition sequences. This is a
gross cost sample including loop and timing overhead under emulation. No production log or timing service
is added. Missing optional features require separate capable hardware
qualification. Review KPTI, enhanced IBRS, RSB handling, store bypass and
CET with the actual target, boot chain and saved thread state before making
a stronger isolation claim.
