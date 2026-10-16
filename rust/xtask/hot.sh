#!/usr/bin/env bash
# The fast UI loop: rebuild, restart the app on fresh fake data, replay a scenario to the screen being worked on,
# and screenshot it. The app stays open afterwards for `chase` to poke at.
#   rust/xtask/hot.sh [to-screen.chase] [--theme slate]     once (about 4–6 s after a one-line edit)
#   rust/xtask/hot.sh [to-screen.chase] --watch              again on every save under crates/*/src
# Theme colours need none of this: the app runs with TITANIUM_THEMES pointing at tokens/themes.json, so saving that
# file repaints the open window at once. The shot lands in target/chase/hot/now.png (plus any `shot` steps in the
# scenario). Nothing here touches a real install, %APPDATA%\Blackbird or a running release build.
set -u
cd "$(dirname "$0")/.."
C=./target/debug/chase.exe
APP="$(cygpath -w "$PWD/target/debug/modlauncher.exe")"
OUT=target/chase/hot
to="" theme="" watch=0
while [ $# -gt 0 ]; do
  case "$1" in
    --theme) theme="$2"; shift ;;
    --watch) watch=1 ;;
    *) to="$1" ;;
  esac
  shift
done

now() { date +%s.%N; }
secs() { python -c "print(f'{$2-$1:.1f}')"; }
stop_ours() {
  powershell -NoProfile -Command "Get-CimInstance Win32_Process -Filter \"Name='modlauncher.exe'\" | ? { \$_.ExecutablePath -eq '$APP' } | % { Stop-Process -Id \$_.ProcessId -Force }" >/dev/null 2>&1
}

template="$PWD/target/check-template"
if [ ! -f "$template/settings.json" ]; then
  powershell -NoProfile -ExecutionPolicy Bypass -File xtask/fake-bo3/make.ps1 -Data "$(cygpath -w "$template")" >/dev/null || exit 100
fi
export BLACKBIRD_DATA_DIR="$PWD/target/hot-data" BLACKBIRD_MICA=0 BLACKBIRD_FAKE_STEAM=1
export TITANIUM_THEMES="$(cygpath -w "$PWD/crates/titanium/tokens/themes.json")"
export BLACKBIRD_STABLE_PIPE="h$(printf '%s' "$PWD" | md5sum | cut -c1-8)"

once() {
  local t0 t1 t2 t3 t4
  t0=$(now)
  # Quitting through the app's own probe is quick and can only reach this build's app; the process scan is the
  # fallback for an app that isn't answering.
  local pid gone=0; pid=$(cat target/debug/chase-sessions/current 2>/dev/null)
  if [ -n "$pid" ] && $C quit >/dev/null 2>&1; then
    for _ in $(seq 1 40); do
      tasklist //FI "PID eq $pid" //NH 2>/dev/null | grep -q modlauncher || { gone=1; break; }
      sleep 0.05
    done
  fi
  [ $gone = 1 ] || stop_ours
  if ! built=$(cargo build -q -p blackbird -p chase --features blackbird/chase 2>&1); then
    echo "$built" | grep -E "^(error|warning)|-->|^\s+\|" | head -40
    echo "build failed"
    return 1
  fi
  t1=$(now)
  rm -rf "$BLACKBIRD_DATA_DIR" && cp -r "$template" "$BLACKBIRD_DATA_DIR"
  python -c "
import json,sys; p=sys.argv[1]; d=json.load(open(p,encoding='utf-8-sig'))
d.update(WindowX=40.0,WindowY=40.0,WindowWidth=1536.0,WindowHeight=1095.0,WindowMaximized=False)
json.dump(d,open(p,'w',encoding='utf-8'))" "$BLACKBIRD_DATA_DIR/settings.json"
  if ! started=$($C launch app 2>&1); then echo "launch failed: $started"; return 1; fi
  [ -n "$theme" ] && $C set theme "$theme" >/dev/null
  t2=$(now)
  mkdir -p "$OUT"
  if [ -n "$to" ]; then
    if ! replayed=$($C run --shots "$OUT" "$to" 2>&1); then echo "$replayed" | sed 's/^chase: //'; return 1; fi
  fi
  t3=$(now)
  $C shot --out "$OUT/now.png" >/dev/null
  t4=$(now)
  echo "ready in $(secs "$t0" "$t4") s (build $(secs "$t0" "$t1"), launch $(secs "$t1" "$t2"), replay $(secs "$t2" "$t3"), shot $(secs "$t3" "$t4")) → $OUT/now.png"
}

if [ $watch = 0 ]; then
  once
  exit $?
fi

# Watch: poll for saves (Git Bash has no file notifications), coalescing a burst of saves into one rebuild.
stamp=target/hot.stamp
touch "$stamp"
once
echo "watching crates/*/src${to:+ and $to} (Ctrl+C to stop)"
while true; do
  sleep 0.4
  changed=$(find crates/*/src ${to:+"$to"} -newer "$stamp" -type f \( -name '*.rs' -o -name '*.chase' \) 2>/dev/null | head -1)
  [ -z "$changed" ] && continue
  sleep 0.3
  touch "$stamp"
  echo "── ${changed}"
  once
done
