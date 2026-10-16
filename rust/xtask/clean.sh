#!/usr/bin/env bash
# Disk check for the Rust build. Each agent worktree builds its own rust/target (several GB), and incremental caches
# grow without bound; twice they filled the disk mid-build (and a full disk shows up as a rustc crash).
#   rust/xtask/clean.sh           report what's using space
#   rust/xtask/clean.sh --apply   delete worktree targets and incremental caches (all rebuildable)
# Never touches target/fake-bo3, target/*-data or anything outside build output.
set -u
cd "$(dirname "$0")/../.."
apply=0; [ "${1:-}" = "--apply" ] && apply=1

report() { [ -e "$1" ] && printf "%8s  %s\n" "$(du -sh "$1" 2>/dev/null | cut -f1)" "$1"; }

echo "free: $(df -h . | awk 'NR==2 {print $4 " of " $2}')"
targets=()
for t in ../.claude/worktrees/*/rust/target; do [ -d "$t" ] && targets+=("$t"); done
caches=()
for c in rust/target/*/incremental rust/target/*/*/incremental; do [ -d "$c" ] && caches+=("$c"); done
report rust/target
for t in "${targets[@]}"; do report "$t"; done
for c in "${caches[@]}"; do report "$c"; done

if [ $apply = 1 ]; then
  for p in "${targets[@]}" "${caches[@]}"; do rm -rf "$p" && echo "removed $p"; done
  echo "free: $(df -h . | awk 'NR==2 {print $4}')"
elif [ ${#targets[@]} -gt 0 ] || [ ${#caches[@]} -gt 0 ]; then
  echo "run with --apply to delete the worktree targets and incremental caches above"
fi
