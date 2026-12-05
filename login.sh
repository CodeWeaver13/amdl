#!/bin/bash
set -euo pipefail

if [[ ! -t 0 || ! -t 1 ]]; then
  echo "请在 SSH 终端运行此脚本。" >&2
  exit 1
fi
state="${AMDL_STATE:-$HOME/.local/state/amdl-web}"
exec 9>"$state/wrapper-operation.lock"
if ! flock -n 9; then
  echo "网页正在切换下载器登录，请等它完成。" >&2
  exit 1
fi
systemctl --user stop amdl-wrapper.service
trap 'stty echo; systemctl --user start amdl-wrapper.service' EXIT
/bin/bash "$(dirname -- "$0")/wrapper-vm.sh" login
