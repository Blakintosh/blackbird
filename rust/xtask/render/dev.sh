#!/usr/bin/env bash
# Dev loop for the Rust app against the fake install: stop only our own dev build, rebuild, relaunch under Chase.
#   target/dev.sh [build|launch|both]   (default both)
set -u
cd "$(dirname "$0")/../.."
export TEMP="$PWD/target/chase-tmp" TMP="$PWD/target/chase-tmp" BLACKBIRD_DATA_DIR="$PWD/target/fake-data"
mkdir -p "$TEMP"
what="${1:-both}"
powershell -NoProfile -Command "Get-CimInstance Win32_Process -Filter \"Name='modlauncher.exe'\" | ? { \$_.ExecutablePath -like 'J:\Github\blackbird-public\rust\target\*' } | % { Stop-Process -Id \$_.ProcessId -Force }" >/dev/null 2>&1
if [ "$what" != launch ]; then
  cargo build -p blackbird --features chase 2>&1 | grep -E "^error" -A10 | head -60
fi
if [ "$what" != build ]; then
  (./target/debug/chase.exe launch app >/dev/null 2>&1 &)
  for _ in $(seq 1 30); do
    sleep 1
    timeout 5 ./target/debug/chase.exe tree 2>/dev/null | grep -q "TreeItem" && break
  done
  echo "launched"
fi
