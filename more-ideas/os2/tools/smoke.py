"""Disposable headless acceptance test. Never touches out/orion.img."""
import contextlib
import hashlib
import json
from pathlib import Path
import socket
import subprocess
import tempfile
import time

import orion
import relay

LOG = orion.OUT / "boot.log"


class VM:
    def __init__(self, proc):
        self.proc = proc

    def qmp(self, cmd, **args):
        self.proc.stdin.write(json.dumps(dict(execute=cmd, arguments=args))+"\n")
        self.proc.stdin.flush()
        for line in iter(self.proc.stdout.readline, ""):
            result = json.loads(line)
            if "error" in result:
                raise RuntimeError(result)
            if "return" in result:
                return result["return"]
        raise RuntimeError("QEMU exited early")

    def keys(self, *keys):
        for k in keys:
            self.qmp("send-key", keys=[dict(type="qcode", data=k)], **{"hold-time": 30})
            time.sleep(.105)

    def wait(self, event, count=1):
        deadline = time.monotonic()+45
        while time.monotonic() < deadline:
            log = LOG.read_text()
            if log.splitlines().count(event) >= count:
                print("Observed", event, flush=True)
                return
            if self.proc.poll() is not None or "panic" in log or "failed" in log or "disk error" in log:
                break
            time.sleep(.12)
        self.capture("failure")
        raise AssertionError((event, log))

    def capture(self, name):
        time.sleep(.4)
        self.qmp("screendump", filename=str(orion.OUT / (name+".png")), format="png")


@contextlib.contextmanager
def machine(disk, ports, live=False):
    command = orion.launch(disk, live=live, headless=True, ports=ports)
    LOG.write_text("")
    with subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as p:
        vm = VM(p)
        try:
            vm.qmp("qmp_capabilities")
            yield vm
        finally:
            if p.poll() is None:
                p.stdin.write('{"execute":"quit"}\n')
                p.stdin.flush()
                try:
                    p.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    # Some Windows builds stall tearing down socket backends.
                    # This process owns only the disposable test disk.
                    p.kill()
                    p.wait()


def check_file(disk, expected):
    with disk.open("rb") as f:
        assert f.read(12) == b"ORION-SYSTEM"
        f.seek(orion.DATA*512)
        slots = [f.read(512), f.read(512)]
    valid = [b for b in slots if hashlib.sha256(b[:480]).digest() == b[480:]]
    latest = max(valid, key=lambda b: int.from_bytes(b[8:16], "little"))
    assert latest[80:80+latest[64]] == expected
    print("Read back", expected, flush=True)


def main():
    password = "orion123"
    with tempfile.TemporaryDirectory(dir=orion.OUT) as tmp, socket.socket(
            socket.AF_INET, socket.SOCK_DGRAM) as peer:
        peer.bind(("127.0.0.1", 0))
        peer.settimeout(6)
        disk = Path(tmp) / "test.img"
        ports = (peer.getsockname()[1], 0)
        with machine(disk, ports) as vm:
            vm.wait("setup")
            vm.capture("install")
            vm.keys(*password, "ret", *password, "ret")
            vm.wait("installed")
            vm.capture("login")
            vm.keys("x", "ret")
            vm.wait("rejected")
            vm.keys(*password, "ret")
            vm.wait("desktop")
            vm.keys(*"hello", "ret")
            vm.wait("saved")
            vm.keys("tab", *"ping")
            for i, provider in enumerate(("Claude", "Codex"), 1):
                if i == 2:
                    vm.keys("f3")
                vm.keys("ret")
                vm.wait("sent", i)
                packet, address = peer.recvfrom(2048)
                assert relay.decode(packet)[1:] == (provider, "ping")
                peer.sendto(relay.handle(packet, "mock"), address)
                vm.wait("reply", i)
            vm.capture("desktop")
            vm.keys("esc")
            vm.wait("locked")
        check_file(disk, b"hello")
        with machine(disk, ports) as vm:
            vm.wait("login")
            vm.keys(*password, "ret")
            vm.wait("desktop")
            vm.keys("x", "ret")
            vm.wait("saved")
        check_file(disk, b"hellox")
        # Damage only the newest copy. The previous commit must survive.
        with disk.open("r+b") as f:
            f.seek((orion.DATA + 1)*512+80)
            f.write(b"!")
        with machine(disk, ports) as vm:
            vm.wait("login")
            vm.keys(*password, "ret")
            vm.wait("desktop")
            vm.keys("y", "ret")
            vm.wait("saved")
        check_file(disk, b"helloy")
        print("PASS   Native boot, installation, login, notes, Ethernet and cold boot.")


if __name__ == "__main__":
    main()
