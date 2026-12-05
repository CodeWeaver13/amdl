#!/bin/bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
runtime="${AMDL_RUNTIME:-$HOME/.local/share/amdl-web-runtime}"
go_dir="${AMDL_GO_ROOT:-$HOME/.gvm/gos/go1.23.1}"
stage="$(mktemp -d .container-runtime.XXXXXXXX)"
trap 'rm -rf "$stage"' EXIT
cp -a "$runtime/qemu" "$stage/"
install -m 0644 "$runtime/vmlinuz" "$runtime/wrapper-initramfs.cpio.gz" "$stage/"
mkdir "$stage/go"
for item in api bin lib misc pkg src go.env VERSION LICENSE PATENTS; do
  cp -a "$go_dir/$item" "$stage/go/"
done
test ! -e container-runtime || rm -rf container-runtime
mv "$stage" container-runtime
