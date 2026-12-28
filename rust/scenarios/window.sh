#!/usr/bin/env bash
# BB-SET-09, BB-WIN-12: the window reopens where it was. A script scenario, because it restarts the app and moves
# the real window (`chase window`). `chase check` runs it with the app stopped, $C (chase) and $DATA (a fresh data folder)
# set; it launches and quits the app itself. Positions are logical pixels. Win32's visible frame differs
# from GPUI's window rect by the 1 px border and the custom title bar's top inset, so ±6 px; a place that wasn't
# restored is hundreds of pixels out.
set -u
fail() { echo "    $*"; exit 1; }
near() { local d=$(( $1 - $2 )); [ "${d#-}" -le 6 ]; }
rect() { "$C" window "$@" | tr -d '\r'; }
saved() { python -c "import json,sys;d=json.load(open(sys.argv[1],encoding='utf-8-sig'));print(int(d['WindowX']),int(d['WindowY']))" "$DATA/settings.json" 2>/dev/null | tr -d '\r'; }
seed() { python -c "
import json,sys; p=sys.argv[1]; d=json.load(open(p,encoding='utf-8-sig'))
d.update(WindowX=float(sys.argv[2]),WindowY=float(sys.argv[3]),WindowWidth=float(sys.argv[4]),WindowHeight=float(sys.argv[5]),WindowMaximized=sys.argv[6]=='1')
json.dump(d,open(p,'w',encoding='utf-8'))" "$DATA/settings.json" "$@"; }
quit() { "$C" quit >/dev/null || fail "the app didn't quit cleanly"; }

# 1. A saved place and size are where it opens.
seed 240 160 1100 700 0
$C launch app >/dev/null || fail "the app didn't start"
read -r x y w h max <<<"$(rect)"
near "$x" 240 && near "$y" 160 && near "$w" 1100 && near "$h" 700 || fail "opened at $x,$y ${w}×$h, wanted 240,160 1100×700"
echo "    opened at the saved place: $x,$y ${w}×$h"

# 2. Moving it, as a drag would, is saved.
read -r x y _ <<<"$(rect --move 400,220)"
# The settings model writes a moment after the last change.
for _ in $(seq 1 50); do
  read -r sx sy <<<"$(saved)"
  near "${sx:-0}" 400 && near "${sy:-0}" 220 && break
  sleep 0.1
done
near "${sx:-0}" 400 && near "${sy:-0}" 220 || fail "moved to $x,$y but settings say $sx,$sy"
echo "    moving it saved $sx,$sy"
quit

# 3. It reopens where it was moved to.
$C launch app >/dev/null || fail "the app didn't restart"
read -r x y w h max <<<"$(rect)"
near "$x" 400 && near "$y" 220 || fail "reopened at $x,$y, wanted 400,220"
echo "    reopened where it was moved: $x,$y"
quit

# 4. A place on a monitor that's gone is centred instead, and a maximized window reopens maximized.
seed -5000 -5000 1000 640 1
$C launch app >/dev/null || fail "the app didn't start off-screen"
read -r x y w h max <<<"$(rect)"
[ "$max" = 1 ] || fail "closed maximized but reopened at $x,$y ${w}×$h, not maximized"
[ "$x" -gt -3000 ] || fail "opened off-screen at $x,$y"
echo "    an unplugged monitor's place reopens on screen, maximized"
quit
