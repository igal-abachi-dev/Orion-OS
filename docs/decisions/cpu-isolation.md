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
| FP and SIMD | IPC-A1 eagerly restores before user entry and saves before changing roots. Keep TS set outside supported transitions and for the legacy no-vector child fixture. |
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

## IPC-A1 thread state

The private, 64-byte aligned slot is bounded at 832 bytes. The charged
context slab holds two rows per block. Only standalone lab probes reserve
a separate metadata page. CPUID leaf 0xD selects the active standard
image (576 bytes for x87/SSE, 832 with AVX). CPU installation checks the
active length after XSETBV. Bind the resulting CPU-local profile to the
executing adapter. Reinstall it after resume and independently on every
destination CPU. Each restore checks the thread layout against that local
profile and checks live CR4 controls before reading XCR0. Reject incompatible
destinations. Initialize the control words, empty x87 tags and zero payload
even on reuse. Clear x87 pointers with FNINIT before restoring. See the
[Intel SDM, chapter 13](https://cdrdv2-public.intel.com/843827/253665-sdm-vol-1-dec-24.pdf#page=336)
and [AMD64 system programming manual](https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/programmer-references/24593.pdf).

The single CPU keeps interrupts masked in the kernel. DS, ES, FS and GS
selectors are restricted to null or valid user GDT entries. TLS uses FS,
user GS is flat and FSGSBASE stays off. The former no-vector M2 child
still demonstrates #NM. IPC-A1 uses a lab-only user INT3 gate. Timer
preemption and real CPU migration require separate evidence. No change
to predictor policy or direct clock access. AVX-512 and AMX remain disabled.
CET requires checked shadow-stack mappings, an entry and unwind contract,
compatible binaries and context support before EVOLVE-A2 can enable it.

## USER-G3 single-CPU invalidation

Read CR3 before selection and skip the write only for an identical root with
PCID and global pages disabled. The local page-table adapter invalidates
changed addresses and detached tables synchronously. Changing roots flushes
inactive translations. Revisit this contract before PCID or AP user entry.
The lab counts XSAVE CPUID queries and user-root CR3 writes across paired
returns and tests same-address remapping with the old frame still retained.

## Restricted init on shared supervisor roots

The bare build requires SMEP, SMAP and an accepted RDCL policy before user
entry. The policy trusts CPU identification and the hypervisor supplying it.
For Intel, CPUID.7.0:EDX[29] must advertise IA32_ARCH_CAPABILITIES before
Quartz reads MSR 0x10a and requires RDCL_NO (bit zero).
[Intel architectural enumeration](https://www.intel.com/content/www/us/en/developer/articles/technical/software-security-guidance/technical-documentation/cpuid-enumeration-and-architectural-msrs.html)

The AMD path uses a bounded list of Zen families (17h, 19h, 1Ah) based on
AMD's documented variant 3 behavior. Other families and unknown vendors
halt before Ring 3 pending qualification or reviewed KPTI.
[AMD guidance on speculative execution, page 3](https://docs.amd.com/api/khub/documents/vbhMWnxkkda5Mz6LirjB_Q/content#page=3)

The synthetic lab can exercise older and incomplete feature profiles. The
bare init receives an empty bootstrap record and private runtime pages.
Its successful exit terminates the current boot sequence.
