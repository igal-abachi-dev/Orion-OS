"""Build Orion, make a GPT/FAT32 installer, and run it on a private QEMU PC."""
import argparse
import os
from pathlib import Path
import secrets
import shutil
import struct
import subprocess
import uuid
import zlib

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "out"
SOURCE = OUT / "installer.img"
DISK = OUT / "orion.img"
TARGET = "x86_64-unknown-uefi"
SECTORS, ESP, DATA = 131072, 2048, 100352
FAT = 768
FIRST = ESP + 32 + FAT * 2


def guid(value):
    return uuid.UUID(value).bytes_le


def make_image(binary):
    """One cluster per sector. Clusters 2..4 are /, EFI and BOOT."""
    clusters = (len(binary) + 511) // 512
    end = FIRST + 3 + clusters
    if end > 8192 or not clusters:
        raise ValueError("EFI payload outside installer bounds")
    img = bytearray(end * 512)
    img[:12] = b"ORION-SOURCE"
    struct.pack_into("<I", img, 16, end)
    struct.pack_into("<B3sB3sII", img, 446, 0, b"\0\x02\0", 0xee, b"\xff"*3, 1, SECTORS-1)
    img[510:512] = b"\x55\xaa"

    entries = bytearray(128 * 128)
    for i, (kind, lo, hi, name) in enumerate([
        ("c12a7328-f81f-11d2-ba4b-00a0c93ec93b", ESP, DATA-1, "Orion EFI"),
        ("b7cc0462-082d-49bf-9f66-5c46fdfa9ddd", DATA, SECTORS-34, "Orion Data"),
    ]):
        struct.pack_into("<16s16sQQQ72s", entries, i*128, guid(kind),
                         uuid.uuid4().bytes_le, lo, hi, 0, name.encode("utf-16le"))
    disk_id = uuid.uuid4().bytes_le

    def header(at, backup, start):
        b = bytearray(512)
        struct.pack_into("<8sIIIIQQQQ16sQIII", b, 0, b"EFI PART", 0x10000, 92, 0, 0,
                         at, backup, 34, SECTORS-34, disk_id, start, 128, 128, zlib.crc32(entries))
        struct.pack_into("<I", b, 16, zlib.crc32(b[:92]))
        return b
    img[512:1024] = header(1, SECTORS-1, 2)
    img[1024:34*512] = entries

    bpb = bytearray(512)
    struct.pack_into("<3s8sHBHBHHBHHHII", bpb, 0, b"\xeb\x58\x90", b"ORION   ",
                     512, 1, 32, 2, 0, 0, 248, 0, 63, 255, ESP, DATA-ESP)
    struct.pack_into("<IHHIHH", bpb, 36, FAT, 0, 0, 2, 1, 6)
    struct.pack_into("<BBBI11s8s", bpb, 64, 128, 0, 41, 0x01020304, b"ORION      ", b"FAT32   ")
    bpb[510:] = b"\x55\xaa"
    info = bytearray(512)
    info[:4] = b"RRaA"
    struct.pack_into("<4sII", info, 484, b"rrAa", DATA-end, clusters+5)
    info[510:] = b"\x55\xaa"
    for offset in [ESP, ESP+6]:
        img[offset*512:(offset+2)*512] = bpb + info
    eoc = 0x0fffffff
    table = [0x0ffffff8, eoc, eoc, eoc, eoc] + list(range(6, 5+clusters)) + [eoc]
    for offset in [ESP+32, ESP+32+FAT]:
        struct.pack_into(f"<{len(table)}I", img, offset*512, *table)

    def entry(directory, slot, name, first, size=0):
        off = (FIRST + directory-2)*512 + slot*32
        struct.pack_into("<11sB14xHI", img, off, name.ljust(11, b" "), 32 if size else 16, first, size)
    entry(2, 0, b"EFI", 3)
    for d, parent in [(3, 0), (4, 3)]:
        entry(d, 0, b".", d)
        entry(d, 1, b"..", parent)
    entry(3, 2, b"BOOT", 4)
    entry(4, 2, b"BOOTX64 EFI", 5, len(binary))
    start = (FIRST+3)*512
    img[start:start+len(binary)] = binary
    with SOURCE.open("wb") as f:
        f.write(img)
        f.seek((SECTORS-33)*512)
        f.write(entries)
        f.write(header(SECTORS-1, 1, SECTORS-33))


def cargo_environment(uefi=False):
    env = os.environ.copy()
    # Use the workspace-local, matching Rust distribution when provisioned.
    cache = ROOT / ".cache"
    sysroot = cache / "sysroot"
    if (sysroot / "lib/rustlib" / TARGET).exists() and (cache / "cargo/registry").exists():
        env.setdefault("CARGO_HOME", str(cache / "cargo"))
        env.setdefault("CARGO_NET_OFFLINE", "true")
        if uefi:
            env.setdefault("CARGO_ENCODED_RUSTFLAGS", "\x1f".join(
                ["--sysroot", str(sysroot), "--cfg", 'sha2_backend="soft"']))
    return env


def build():
    env = cargo_environment(uefi=True)
    subprocess.run(["cargo", "build", "--release", "--locked", "--target", TARGET],
                   cwd=ROOT, check=True, env=env)
    binary = (ROOT / "target" / TARGET / "release/orion.efi").read_bytes()
    dest = OUT / "EFI/BOOT/BOOTX64.EFI"
    dest.parent.mkdir(exist_ok=True, parents=True)
    dest.write_bytes(binary)
    make_image(binary)
    print(f"Built {dest} ({len(binary)} bytes) and {SOURCE}", flush=True)


def launch(disk=DISK, live=False, headless=False, ports=(48221,48222)):
    local = ROOT / ".cache/qemu/qemu-system-x86_64.exe"
    exe = os.getenv("QEMU") or (str(local) if local.exists() else shutil.which("qemu-system-x86_64"))
    if not exe:
        raise SystemExit("Set QEMU to the path of qemu-system-x86_64.")
    share = Path(exe).resolve().parent / "share"
    code = Path(os.getenv("OVMF_CODE", share / "edk2-x86_64-code.fd"))
    nvram = Path(os.getenv("OVMF_VARS", share / "edk2-i386-vars.fd"))
    if not code.is_file() or not nvram.is_file():
        raise SystemExit("Set OVMF_CODE and OVMF_VARS to a matching non-secure OVMF pair.")
    cmd = [exe, "-machine", "pc", "-accel", "tcg", "-cpu", "max,-hypervisor" if live else "max",
           "-m", "256", "-smp", "1", "-no-reboot", "-vga", "std",
           "-drive", f"if=pflash,format=raw,readonly=on,file={code}",
           "-drive", f"if=pflash,format=raw,snapshot=on,file={nvram}",
           "-serial", "none", "-monitor", "none", "-debugcon", "stdio"]
    installed = False
    if live:
        cmd += ["-nic", "none"]
    else:
        if not disk.exists():
            with disk.open("xb") as f:
                f.write(b"ORION-TARGET".ljust(32, b"\0") + secrets.token_bytes(16))
                f.truncate(SECTORS*512)
        with disk.open("rb") as f:
            marker = f.read(12)
        if disk.stat().st_size != SECTORS*512 or marker not in (b"ORION-TARGET", b"ORION-SYSTEM"):
            raise SystemExit("Refusing unknown disk. Preserve it for inspection.")
        installed = marker == b"ORION-SYSTEM"
        cmd += ["-drive", f"file={disk},id=dst,format=raw,if=none",
                "-device", "ide-hd,drive=dst,bus=ide.0,serial=ORION-SANDBOX" + (",bootindex=1" if installed else ""),
                "-netdev", f"socket,id=wire,udp=127.0.0.1:{ports[0]},localaddr=127.0.0.1:{ports[1]}",
                "-device", "ne2k_isa,netdev=wire,mac=52:54:00:4f:53:32"]
    if live or not installed:
        cmd += ["-drive", f"file={SOURCE},id=src,if=none,format=raw,snapshot=on",
                "-device", "ide-hd,drive=src,bus=ide.1,serial=ORION-INSTALL,bootindex=1"]
    if headless:
        cmd += ["-display", "none", "-qmp", "stdio"]
        cmd[cmd.index("-debugcon")+1] = "file:" + str(OUT / "boot.log")
    return cmd


if __name__ == "__main__":
    args = argparse.ArgumentParser()
    args.add_argument("action", choices=["build", "run", "live", "test"])
    action = args.parse_args().action
    if action in ("build", "test") or not SOURCE.exists():
        build()
    if action == "test":
        import sys
        subprocess.run(["cargo", "test", "--lib", "--locked"], cwd=ROOT, check=True, env=cargo_environment())
        subprocess.run([sys.executable, "-m", "unittest", "discover", "-s", "tests"], cwd=ROOT, check=True)
        subprocess.run([sys.executable, "tools/smoke.py"], cwd=ROOT, check=True)
    elif action != "build":
        raise SystemExit(subprocess.call(launch(live=action == "live"), cwd=ROOT))
