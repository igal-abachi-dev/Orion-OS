#!/usr/bin/env bash
# Placeholder QEMU launcher for NovaOS.
# Will be expanded once the UEFI image pipeline produces a bootable disk/ESP.

set -euo pipefail

echo "NovaOS QEMU runner (skeleton)"
echo ""
echo "Once the bootloader produces an ESP or disk image, this script will run:"
echo ""
echo "  qemu-system-x86_64 \\"
echo "    -drive if=pflash,format=raw,readonly=on,file=OVMF_CODE.fd \\"
echo "    -drive if=pflash,format=raw,file=OVMF_VARS.fd \\"
echo "    -drive format=raw,file=fat:rw:esp \\"
echo "    -serial mon:stdio \\"
echo "    -m 512M"
echo ""
echo "See ARCHITECTURE.md and the boot/ crate for the intended flow."
