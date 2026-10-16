#!/usr/bin/env bash
# Stability soak with outcome checks, on the release build with the probe (CARGO_TARGET_DIR=target/perf) against the
# fake install (xtask/fake-bo3/make.ps1). Run from rust/: bash xtask/render/soak.sh [cycles]
set -u
cd "$(dirname "$0")/../.."
export TEMP="$PWD/target/chase-tmp" TMP="$PWD/target/chase-tmp" BLACKBIRD_DATA_DIR="$PWD/target/fake-data"
C=./target/perf/release/chase.exe
N="${1:-10}"; fails=0
c() { timeout 10 $C "$@" >/dev/null 2>&1; }
status_of() { python -c "import json,sys;d=json.load(open('target/fake-data/settings.json',encoding='utf-8-sig'));print(d['Projects'].get(sys.argv[1],{}).get('LastBuildStatus'))" "$1"; }
stamp_of() { python -c "import json,sys;d=json.load(open('target/fake-data/settings.json',encoding='utf-8-sig'));print(d['Projects'].get(sys.argv[1],{}).get('LastBuildTimestamp'))" "$1"; }
games() { tasklist //FI "IMAGENAME eq BlackOps3.exe" 2>/dev/null | grep -ci blackops3; }
check() { if [ "$2" = "$3" ]; then echo "  ok   $1 ($2)"; else echo "  FAIL $1: got '$2', want '$3'"; fails=$((fails+1)); fi; }
mem() { powershell -NoProfile -Command "\$p=Get-Process -Id $pid; '{0:N1} MB private, {1} handles, {2} threads' -f (\$p.PrivateMemorySize64/1MB), \$p.HandleCount, \$p.Threads.Count"; }

powershell -NoProfile -Command "Get-CimInstance Win32_Process | ? { \$_.ExecutablePath -like 'J:\Github\blackbird-public\rust\target\*' } | % { Stop-Process -Id \$_.ProcessId -Force }" >/dev/null
($C launch app >/dev/null 2>&1 &)
for _ in $(seq 1 30); do sleep 1; timeout 5 $C tree 2>/dev/null | grep -q TreeItem && break; done
pid=$(powershell -NoProfile -Command "(Get-CimInstance Win32_Process -Filter \"Name='modlauncher.exe'\" | ? { \$_.ExecutablePath -like 'J:\Github\blackbird-public\rust\target\*' }).ProcessId" | tr -d '\r')
echo "start: $(mem)"
for i in $(seq 1 "$N"); do
  echo "cycle $i"
  echo "{}" > "target/fake-bo3/usermaps/zm_fake/gdts/soak$i.gdt"
  c click 'role:treeitem "map:zm_fake"'
  c key ctrl-b; sleep 7.5
  check "build result" "$(status_of map:zm_fake)" "succeeded"
  check "log ends" "$(tail -1 target/fake-data/logs/map_zm_fake_last.log)" "Build completed successfully."
  c key ctrl-b; sleep 0.8; c click 'role:button "Cancel"'; sleep 1.5
  check "cancel result" "$(status_of map:zm_fake)" "cancelled"
  check "tools stopped" "$(tasklist | grep -ci 'dragon.exe\|gdtdb.exe')" "0"
  c click 'role:button "Run"'; sleep 1.5
  check "game started" "$(games)" "1"
  c click 'role:button "Close"'; sleep 1.5
  check "game closed" "$(games)" "0"
  before_map=$(stamp_of map:zm_fake); before_mod=$(stamp_of mod:fake_mod)
  c key ctrl-a; c click 'role:button "Build 2 projects"'; sleep 7
  check "batch map result" "$(status_of map:zm_fake)" "succeeded"
  check "batch mod result" "$(status_of mod:fake_mod)" "succeeded"
  [ "$(stamp_of map:zm_fake)" != "$before_map" ] && [ "$(stamp_of mod:fake_mod)" != "$before_mod" ] && echo "  ok   batch rebuilt both" || { echo "  FAIL batch didn't update both results"; fails=$((fails+1)); }
  c click 'role:treeitem "map:zm_fake"'
done
echo "end: $(mem)"
check "app answering" "$(timeout 5 $C tree | grep -c TreeItem)" "2"
check "settings readable" "$(python -c "import json;json.load(open('target/fake-data/settings.json',encoding='utf-8-sig'));print('yes')")" "yes"
rm -f target/fake-bo3/usermaps/zm_fake/gdts/soak*.gdt
echo "failures: $fails"
