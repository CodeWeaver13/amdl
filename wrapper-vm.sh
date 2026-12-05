#!/bin/bash
set -euo pipefail

runtime="${AMDL_RUNTIME:-$HOME/.local/share/amdl-web-runtime}"
state="${AMDL_STATE:-$HOME/.local/state/amdl-web}"
mode="${1:-serve}"
forward=""
firmware=()
case "$mode" in
  serve) forward=",hostfwd=tcp:127.0.0.1:${AMDL_WRAPPER_PORT:-12340}-:8080" ;;
  login)
    if [[ -s "$state/apple-account" ]]; then
      firmware=(-fw_cfg "name=opt/amdl/apple-account,file=$state/apple-account")
    fi
    ;;
  *) echo "Usage: $0 [serve|login]" >&2; exit 2 ;;
esac
export LD_LIBRARY_PATH="$runtime/qemu/usr/lib/x86_64-linux-gnu"
export QEMU_MODULE_DIR="$runtime/qemu/usr/lib/x86_64-linux-gnu/qemu"

exec "$runtime/qemu/usr/bin/qemu-system-x86_64" \
  -machine pc,accel=tcg -cpu max -smp 2 -m 512 \
  -L "$runtime/qemu/usr/share/qemu" \
  -bios "$runtime/qemu/usr/share/seabios/bios-256k.bin" \
  -kernel "$runtime/vmlinuz" -initrd "$runtime/wrapper-initramfs.cpio.gz" \
  -append "console=ttyS0 quiet rdinit=/init amdl_mode=$mode" \
  -nodefaults -display none -monitor none -serial stdio -no-reboot \
  "${firmware[@]}" \
  -netdev "user,id=amdl-net$forward" -device e1000,netdev=amdl-net,romfile= \
  -drive "file=$state/wrapper-data.img,format=raw,if=virtio"
