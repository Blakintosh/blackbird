#!/usr/bin/env bash
# Runs the Chase scenarios (rust/scenarios/*.chase, and *.sh scripts that drive the app themselves) against the fake install, each in a fresh app on a fresh copy
# of the fake data folder. Nothing here touches a real install, %APPDATA%\Blackbird or a running release build.
#   rust/xtask/check.sh                    every scenario
#   rust/xtask/check.sh scenarios/menus.chase …
# Exit status is the number of failed scenarios.
set -u
cd "$(dirname "$0")/.."
C=./target/debug/chase.exe
APP="$(cygpath -w "$PWD/target/debug/modlauncher.exe" 2>/dev/null || echo "$PWD/target/debug/modlauncher.exe")"

# Only ever stops this build's own app, never another build of Blackbird (a release preview, the installed one).
stop_ours() {
  powershell -NoProfile -Command "Get-CimInstance Win32_Process -Filter \"Name='modlauncher.exe'\" | ? { \$_.ExecutablePath -eq '$APP' } | % { Stop-Process -Id \$_.ProcessId -Force }" >/dev/null 2>&1
}

stop_ours  # an app left open (hot.sh) holds the exe
if ! built=$(cargo build -q -p blackbird -p chase --features blackbird/chase 2>&1); then echo "$built"; exit 100; fi
template="$PWD/target/check-template"
rm -rf "$template"
powershell -NoProfile -ExecutionPolicy Bypass -File xtask/fake-bo3/make.ps1 -Data "$(cygpath -w "$template")" >/dev/null || exit 100

scenarios=("$@")
[ ${#scenarios[@]} -eq 0 ] && scenarios=(scenarios/*.chase scenarios/*.sh)
export BLACKBIRD_DATA_DIR="$PWD/target/check-data" BLACKBIRD_MICA=0 BLACKBIRD_FAKE_STEAM=1
failed=0
stop_ours
for scenario in "${scenarios[@]}"; do
  rm -rf "$BLACKBIRD_DATA_DIR" && cp -r "$template" "$BLACKBIRD_DATA_DIR"
  # A script scenario restarts the app or reaches outside it (the real window); it runs its own app.
  if [[ "$scenario" == *.sh ]]; then
    if out=$(C="$C" DATA="$BLACKBIRD_DATA_DIR" APP_EXE="$APP" bash "$scenario" 2>&1); then
      echo "PASS $scenario"
    else
      echo "FAIL $scenario"; failed=$((failed + 1))
    fi
    echo "$out" | grep -v '^$'
    stop_ours
    continue
  fi
  if ! started=$($C launch app 2>&1); then
    echo "FAIL $scenario: the app didn't start: ${started#chase: }"; failed=$((failed + 1)); stop_ours; continue
  fi
  out=$($C run "$scenario" 2>&1); status=$?
  echo "$out" | sed 's/^chase: //' | grep -v " passed, "
  [ $status -ne 0 ] && failed=$((failed + 1))
  $C quit >/dev/null 2>&1
  for _ in $(seq 1 30); do
    powershell -NoProfile -Command "@(Get-CimInstance Win32_Process -Filter \"Name='modlauncher.exe'\" | ? { \$_.ExecutablePath -eq '$APP' }).Count" | grep -q '^0' && break
    sleep 0.2
  done
  stop_ours
done
# Builds in the scenarios leave their outputs in the fake install; the next run's make.ps1 resets the sources.
echo "${#scenarios[@]} scenarios, $failed failed"
exit $failed
