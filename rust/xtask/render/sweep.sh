#!/usr/bin/env bash
# Copied into the repo from target/; run from rust/: bash xtask/render/dev.sh, then bash xtask/render/sweep.sh <theme>. Needs the fake install (xtask/fake-bo3/make.ps1).
# Full render sweep: every main screen and dialog, in one theme. target/sweep.sh <theme>
set -u
cd "$(dirname "$0")/../.."
export TEMP="$PWD/target/chase-tmp" TMP="$PWD/target/chase-tmp" BLACKBIRD_FAKE_STEAM=1
C=./target/debug/chase.exe
t="$1"; out="target/chase/sweep/$t"; mkdir -p "$out"
c() { timeout 10 $C "$@" >/dev/null 2>&1; }
shot() { sleep "${2:-0.8}"; timeout 10 $C shot --out "$out/$1.png" >/dev/null 2>&1; }
esc() { c key escape; sleep 0.4; }
pal() { c key ctrl-k; sleep 0.5; c type "$1"; sleep 0.4; c key enter; }

c set theme "$t"
c click 'role:treeitem "map:zm_fake"'; shot 01-main-map
c click 'role:treeitem "mod:fake_mod"'; shot 02-main-mod
c key ctrl-a; shot 03-batch
c click '#run-target'; shot 04-run-target-menu; esc
c click 'role:treeitem "map:zm_fake"'
c click '#build-mode'; shot 05-build-mode-menu; esc
c click '#launch-config'; shot 06-launch-config-menu; esc
c click '#preset'; shot 07-preset-menu; esc
c click 'role:button "File"'; shot 08-file-menu; esc
c click 'role:button "Tools"'; shot 09-tools-menu; esc
c click 'role:button "Help"'; shot 10-help-menu; esc
c key ctrl-k; shot 11-palette; esc
pal "New map or mod"; shot 12-new 1.2; esc
pal "Project info"; shot 13-project-info 1.2; esc
pal "Edit launch config"; shot 14-launch-config-dialog 1.5; esc
c set open setup-doctor; shot 15-setup-doctor 1.2; esc
pal "Components"; shot 16-components 1.5; esc
c key ctrl-shift-u; shot 17-publish 1.5; esc
c set open first-run; shot 18-first-run 1.5; esc
c click 'role:treeitem "mod:fake_mod"'; c click '#run-map'; shot 19-run-map-picker 1.2; esc
c click 'role:treeitem "map:zm_fake"'
echo "{}" > "target/fake-bo3/usermaps/zm_fake/gdts/sweep-$t.gdt"
c key ctrl-b; shot 20-building 1.5; sleep 6; shot 21-built 0.2
rm -f "target/fake-bo3/usermaps/zm_fake/gdts/sweep-$t.gdt"
c click 'role:button "Update ready"'; shot 22-update-chip 0.8; esc
c click 'role:button "Setup Doctor"'; shot 23-doctor-chip 1; esc
echo "swept $t: $(ls "$out" | wc -l) screens"
