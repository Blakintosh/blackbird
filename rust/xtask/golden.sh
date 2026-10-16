#!/usr/bin/env bash
# Screenshot comparison: scenarios/golden/screens.chase in all four themes on the fake install, compared with the
# accepted frames in rust/.golden/ (local to this machine: fonts, scaling and ClearType make frames machine-specific,
# so they aren't committed). Nothing here touches a real install, %APPDATA%\Blackbird or a running release build.
#   rust/xtask/golden.sh              run and compare; changed frames go to target/chase/golden-diff/ side by side
#   rust/xtask/golden.sh --accept     run, then make this run the accepted frames
#   rust/xtask/golden.sh --compare    compare the last run again without re-running
# Exit status is non-zero when any frame needs a look (changed, new, missing, or the same as the frame before it).
set -u
cd "$(dirname "$0")/.."
C=./target/debug/chase.exe
APP="$(cygpath -w "$PWD/target/debug/modlauncher.exe")"
RUN=target/chase/golden-run
BASE=.golden
DIFF=target/chase/golden-diff
mode="${1:-}"

stop_ours() {
  powershell -NoProfile -Command "Get-CimInstance Win32_Process -Filter \"Name='modlauncher.exe'\" | ? { \$_.ExecutablePath -eq '$APP' } | % { Stop-Process -Id \$_.ProcessId -Force }" >/dev/null 2>&1
}

if [ "$mode" != "--compare" ]; then
  stop_ours  # an app left open (hot.sh) holds the exe
  if ! built=$(cargo build -q -p blackbird -p chase --features blackbird/chase 2>&1); then echo "$built"; exit 100; fi
  template="$PWD/target/check-template"
  rm -rf "$template"
  powershell -NoProfile -ExecutionPolicy Bypass -File xtask/fake-bo3/make.ps1 -Data "$(cygpath -w "$template")" >/dev/null || exit 100
  # Frames are taken at one window size, whatever the defaults are (the window reopens at its saved size).
  python -c "
import json,sys; p=sys.argv[1]; d=json.load(open(p,encoding='utf-8-sig'))
d.update(WindowX=40.0,WindowY=40.0,WindowWidth=1536.0,WindowHeight=1095.0,WindowMaximized=False)
json.dump(d,open(p,'w',encoding='utf-8'))" "$template/settings.json"
  # The same Dragon pipe name every run (the log shows it); the tag keeps worktrees apart.
  tag=$(printf '%s' "$PWD" | md5sum | cut -c1-8)
  export BLACKBIRD_DATA_DIR="$PWD/target/check-data" BLACKBIRD_MICA=0 BLACKBIRD_FAKE_STEAM=1 BLACKBIRD_STABLE_PIPE="g$tag"
  rm -rf "$RUN"
  stop_ours
  for theme in graphite slate midnight light; do
    rm -rf "$BLACKBIRD_DATA_DIR" && cp -r "$template" "$BLACKBIRD_DATA_DIR"
    $C launch app >/dev/null || { echo "the app didn't start"; exit 100; }
    $C set theme "$theme" >/dev/null
    if ! out=$($C run --shots "$RUN/$theme" scenarios/golden/screens.chase 2>&1); then
      echo "$out" | sed 's/^chase: //'
      $C quit >/dev/null 2>&1; sleep 1; stop_ours
      exit 101
    fi
    $C quit >/dev/null 2>&1; sleep 1; stop_ours
    echo "$theme: $(ls "$RUN/$theme" | wc -l) frames"
  done
fi

if [ "$mode" = "--accept" ]; then
  rm -rf "$BASE" && cp -r "$RUN" "$BASE"
  echo "accepted $(find "$BASE" -name '*.png' | wc -l) frames into rust/$BASE"
  exit 0
fi
rm -rf "$DIFF"
$C diff "$BASE" "$RUN" --out "$DIFF" 2>&1 | sed 's/^chase: //'
exit "${PIPESTATUS[0]}"
