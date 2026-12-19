# x86 CPU isolation before scheduling

Quartz assumes hostile Ring 3 code, a trusted loader and a single active CPU.
A software compromise of Quartz can still bypass the capability boundary.
Cache, timing, transient execution, contention and physical attacks remain
residual risks. QEMU demonstrates instruction routing and control flow only.

| Control | Policy and fallback |
| --- | --- |
| User clocks and performance counters | Require CR4.TSD set and PCE clear before entry. Confirm readback. A user RDTSC must fault. Future clock services must account for timing exposure. |
| User addresses | Validate the active root and each effective mapping. Fence before the faultable copy, clear AC on trap entry, and restore it only for a valid interrupted operation. |
| Privilege transitions | Fence SWAPGS. Use the leaf 7 subleaf 0 EDX bit 26 indication for PRED_CMD.IBPB on both transitions. Execute VERW with a memory operand before returning to user code when bit 10 advertises MD_CLEAR. |
| Missing features | Skip unadvertised commands. Retain fences, page isolation, timer restrictions and software access validation. No assumption of equivalent coverage. No extrapolation to other vendors' extended CPUID encodings. |
| FP and SIMD | Keep CR0.TS and MP set until IPC-A1 saves and restores every enabled state class. |
| SMP and SMT | Leave secondary threads parked. Before SMP, qualify vendor and microcode combinations, check each CPU, review cross-thread predictor protection and return-stack behavior, and exclude unrelated domains from sibling threads until isolation is demonstrated. |

The [Intel CPUID and MSR reference](https://www.intel.com/content/www/us/en/developer/articles/technical/software-security-guidance/technical-documentation/cpuid-enumeration-and-architectural-msrs.html)
and [mitigation guidance](https://www.intel.com/content/www/us/en/developer/articles/technical/software-security-guidance/technical-documentation/speculative-execution-side-channel-mitigations.html)
describe the architectural controls. IBPB is a command, so Quartz checks
enumeration before writing it and does not attempt readback. LFENCE alone
cannot establish resistance on every microarchitecture.

USER-E7 records a lab mask (bit 0 for IBPB and bit 1 for MD_CLEAR) and
guest TSC ticks for 64 pairs of the transition sequences. This is a
gross cost sample including loop and timing overhead under emulation. No production log or timing service
is added. Missing optional features require separate capable hardware
qualification. Review KPTI, enhanced IBRS, RSB handling, store bypass and
CET with the actual target, boot chain and saved thread state before making
a stronger isolation claim.
