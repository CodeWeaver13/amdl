#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
mode="${1:-desktop}"
# Pin the runtime assets independently of the application version.
version=0.1.4
guest_asset="amdl-wrapper-assets_${version}.tar.gz"
release="https://github.com/CodeWeaver13/amdl/releases/download/v$version"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

get_asset() {
  local name="$1" hash
  hash=$(awk -v file="$name" '$2 == file {print $1}' "$root/build-assets.sha256")
  [[ "$hash" =~ ^[a-f0-9]{64}$ ]]
  if [[ -n "${AMDL_RELEASE_ASSET_DIR:-}" ]]; then
    cp "$AMDL_RELEASE_ASSET_DIR/$name" "$scratch/$name"
  else
    curl -fL --retry 2 "$release/$name" -o "$scratch/$name"
  fi
  verify_digest "$hash" "$name"
}

verify_digest() {
  local hash="$1" name="$2"
  if command -v sha256sum >/dev/null; then
    (cd "$scratch"; printf '%s  %s\n' "$hash" "$name" | sha256sum -c -)
  else
    (cd "$scratch"; printf '%s  %s\n' "$hash" "$name" | shasum -a 256 -c -)
  fi
}

case "$mode" in
  desktop)
    get_asset "$guest_asset"
    tar -xzf "$scratch/$guest_asset" -C "$root"
    ;;
  web)
    asset="amdl-studio_${version}_linux_amd64.deb"
    get_asset "$asset"
    dpkg-deb -x "$scratch/$asset" "$scratch/deb"
    runtime="$scratch/deb/usr/lib/AMDL Studio/amdl-runtime"
    # The desktop installer overlays its own guest init. Docker still uses the
    # unmodified guest with the existing Web wrapper shutdown behavior.
    get_asset "$guest_asset"
    tar -xzf "$scratch/$guest_asset" -C "$scratch"
    guest="$scratch/desktop/assets/wrapper"
    go_archive=go1.23.1.linux-amd64.tar.gz
    curl -fL --retry 2 "https://go.dev/dl/$go_archive" -o "$scratch/$go_archive"
    verify_digest 49bbb517cfa9eee677e1e7897f7cf9cfdbcf49e05f61984a2789136de359f9bd "$go_archive"
    tar -xzf "$scratch/$go_archive" -C "$scratch"
    mkdir -p bin container-runtime
    install -m 0755 "$runtime/bin/"{amdl,amdl-catalog,ffmpeg} bin/
    install -m 0644 "$guest/"{vmlinuz,wrapper-initramfs.cpio.gz} container-runtime/
    cp -a "$runtime/wrapper/qemu" "$scratch/go" container-runtime/
    ;;
  *)
    printf 'Usage: %s desktop|web\n' "$0" >&2
    exit 2
    ;;
esac
