Run these in PowerShell from the repo root. There's no desktop or shell to use yet: the kernel boots, runs its checks, prints the results and halts.

1. Run the test

cargo xtask doctor
cargo xtask test-boot --arch x86_64 --case USER-C3
doctor checks your tools and firmware. The second command builds the kernel and a disk image, boots QEMU hidden twice (with and without the debug log), and checks the output. USER-C3 is the furthest case that passes.

You can swap in another case, such as BOOT-C6, MEM-C4 or USER-C2. cargo xtask cases lists them all. USER-C4 should fail for now, because it isn't finished.

2. See the kernel's output

$run = Get-ChildItem out\runs\USER-C3 -Directory | Sort-Object Name | Select-Object -Last 1
Get-Content "$($run.FullName)\logs\serial.log"
Near the end you should see [QZ:BOOT], [QZ:RING3] and [QZ:CHILD]. [QZ:HALT], [QZ:FAULT] or [QZ:PANIC] means something went wrong.

3. Watch it in a QEMU window

The test always hides the window. To see it, boot the disk image from your last run in the same PowerShell session, since this uses $run from step 2:

$qemu = "C:\Program Files\qemu"
& "$qemu\qemu-system-x86_64.exe" `
  -machine q35 -cpu max -accel tcg -m 1024 -smp 1 -nic none -no-reboot `
  -serial stdio `
  -drive "if=pflash,format=raw,unit=0,readonly=on,file=$qemu\share\edk2-x86_64-code.fd" `
  -drive "if=pflash,format=raw,unit=1,snapshot=on,file=$($run.FullName)\vars\vars.fd" `
  -drive "if=none,id=live,format=raw,readonly=on,file=$($run.FullName)\disks\live.img" `
  -device "virtio-blk-pci,drive=live"

You should see a small QUARTZ OK strip at the top left, and the [QZ:...] lines in your terminal. It then stops, which is normal; close the window to exit. This only touches the test image, opened read-only, and never your real disks.

I based this command on the test tool's own QEMU settings, but haven't run it.

The launcher is ready: double-click run-orion.cmd in the repo root. It starts run-orion.ps1, which does the work, so keep the two files together.

I checked the script's syntax and confirmed that QEMU, the firmware and a disk image are where it expects. I didn't start QEMU, so your double-click will be the first real run.

What it does
- Opens your newest USER-C3 image in a QEMU window and shows the [QZ:...] lines in the console.
- Builds and tests the image first if there isn't one yet.
- Keeps the console open at the end so you can read the output.
- Opens the disk image read-only, discards firmware changes, and has no network. It never uses your real disks.

You should see the small QUARTZ OK strip, then the kernel halts. Close the QEMU window to finish.

After you change code, use -Rebuild. A plain double-click opens the last built image, not your latest code. The console shows when that image was built.

You can also run it from a terminal with options:
.\run-orion.cmd -Rebuild
.\run-orion.cmd -Memory 4096
.\run-orion.cmd -Case USER-C2
-Memory 4096 is the quick way to test my theory about the RAM limit.

When USER-C4 passes, change the default $Case near the top of run-orion.ps1 to USER-C4.











 everything is fine. All 18 expected lines are there, in the right order, with no [QZ:HALT], [QZ:FAULT] or [QZ:PANIC]. The launcher works too.

What you saw on screen
- TianoCore is the logo of QEMU's UEFI firmware, the part that runs before your OS. It isn't ours.
- QUARTZ OK is drawn by your own kernel, once it has control of the screen.

What the lines mean

┌─────────────────────┬──────────────────────────────────────────────────────────────────────────────────┐
│        Lines        │                                   What worked                                    │
├─────────────────────┼──────────────────────────────────────────────────────────────────────────────────┤
│ ENTRY, MEM, ARCHIVE │ The kernel started, found about 969 MiB of usable RAM, and loaded its boot files │
├─────────────────────┼──────────────────────────────────────────────────────────────────────────────────┤
│ TRAP, RESUME        │ It handled a deliberate test exception and continued                             │
├─────────────────────┼──────────────────────────────────────────────────────────────────────────────────┤
│ TICK 1–3            │ The timer works                                                                  │
├─────────────────────┼──────────────────────────────────────────────────────────────────────────────────┤
│ DISPLAY, BOOT       │ The screen works and the boot stage is complete (M1)                             │
├─────────────────────┼──────────────────────────────────────────────────────────────────────────────────┤
│ MMU, VMO, COPY      │ Our own page tables, shared memory and safe copying to and from programs work    │
├─────────────────────┼──────────────────────────────────────────────────────────────────────────────────┤
│ INIT, RING3         │ The first program ran in user mode, and invalid returns were blocked             │
├─────────────────────┼──────────────────────────────────────────────────────────────────────────────────┤
│ ABI                 │ System calls work, and forbidden ones were refused                               │
├─────────────────────┼──────────────────────────────────────────────────────────────────────────────────┤
│ CHILD               │ A second program started in its own address space                                │
└─────────────────────┴──────────────────────────────────────────────────────────────────────────────────┘

Three things that look odd but are normal
- TRAP vector=3 is a test the kernel triggers on purpose.
- LOG disabled is expected: this image is the version without the debug log, and the test checks that logging stays off.
- The stray ,0x0) on the first line is leftover firmware text that our line was printed over.

After CHILD the kernel halts, so a frozen window is the correct ending. The next line to look for is [QZ:EXIT], which should appear once USER-C4 is finished.




------------



Working set: physical memory in use right now

This is the more useful number then private bytes(reserved), and 268 MB is fine. It's higher than 115 MB because more (153MB) is happening: the UEFI firmware, the bootloader and the kernel all run, and QEMU translates their code as it goes. Plain QEMU with no disk does much less.

How much does Orion itself use? From the code, the kernel takes roughly 3 MB, mostly a fixed 2.5 MB pool for page tables. The test programs are limited to under 0.4 MB of memory pages. That's very small, but there's no desktop, drivers or file system yet, so it will grow.

What would be a bad sign: once the kernel has halted, memory should stay flat and QEMU's CPU use should be close to 0%. If either keeps climbing, tell me.




 both are good numbers for this stage. Just don't read too much into them yet, because Orion is small partly because it doesn't do much.

Memory
- About 3 MB for the kernel is lean. That's my estimate from the code, not a measurement.
- The extra 153 MB isn't Orion's size. It's mostly QEMU running the firmware, bootloader and kernel, so don't use it to judge your OS.
- The page table pool will have to change. It's the 2.5 MB part, and by my math it only covers about 1.2 GB of RAM. For your 32 GB PC, the current 4 KB pages would need about 64 MB of tables, while 2 MB pages would need only about 128 KB. That's why I suggested large pages.



Boot speed
- Under 2 seconds is good, especially as our launcher uses QEMU's software emulation (-accel tcg), which is much slower than a real CPU.
- It fits the recorded test: that took 3.14 seconds, including a 0.75-second wait at the end to confirm nothing else was printed.
- Most of that time is probably firmware and the bootloader. yep,not our code , The kernel's own part looks very short.
- A real PC may take longer to start, because its firmware has to check real hardware first. Drivers, disk mounting, login and the desktop will add time too.



When the numbers will really matter

┌───────────┬─────────────────────────────────────────────────────────────────────────────┐
│ Milestone │                               What to measure                               │
├───────────┼─────────────────────────────────────────────────────────────────────────────┤
│ M3        │ Time for one message between two programs, and time to recover from a crash │
├───────────┼─────────────────────────────────────────────────────────────────────────────┤
│ M5        │ Disk speed, and time to open the file system                                │
├───────────┼─────────────────────────────────────────────────────────────────────────────┤
│ M7        │ Memory with the desktop open, and time from power-on to login               │
└───────────┴─────────────────────────────────────────────────────────────────────────────┘

It's worth having your agent record boot time and kernel memory in the test evidence from now on. If a change suddenly makes Orion slower or bigger, you'll see which one did it.