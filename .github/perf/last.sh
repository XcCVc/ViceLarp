#!/usr/bin/env bash
# The finished release against the live one. $1: the setting (lines of last-modes.txt); $2: rounds at most; $3: seconds
# from this script's start after which no round begins that would not end in time.
# Each arm is its commit's whole tree with scene.patch over it, the same file for all, and nothing else.
set -uo pipefail
part=$1 rounds=$2 limit=$3
here=$(git rev-parse HEAD)
arms=(live again new)
test=list::heavy_frame_tests::time_heavy_frame
for name in "${arms[@]}"; do
  [ "$name" = new ] && ref=3030ae18 || ref=52ffc3b7
  git clean -fdq crates
  git checkout -q --force --detach "$ref" && git apply --ignore-whitespace ../perf/scene.patch || exit 1
  echo "ARM $name $(git rev-parse HEAD) $(git diff --stat | tail -1)"
  find crates/larp-gpu/src -name '*.rs' -exec touch {} +
  at=$SECONDS
  cargo test --locked --release -p larp-gpu --lib --no-run > "build-$name.txt" 2>&1 || { grep -A12 '^error' "build-$name.txt"; tail -20 "build-$name.txt"; exit 1; }
  exe=$(sed -n 's/.*(\(.*deps.*\.exe\)).*/\1/p' "build-$name.txt" | tail -1 | tr '\\' '/')
  mkdir -p "exes/$name"; cp "$exe" "exes/$name/"
  echo "BUILD $name $((SECONDS - at)) s, $(sha256sum "$exe" | cut -c1-16)"
done
git clean -fdq crates; git checkout -q --force --detach "$here"
mapfile -t modes < <(tr -d '\r' < ../perf/last-modes.txt | grep "^$part ")
longest=0
for ((r = 0; r < rounds; r++)); do
  [ $((SECONDS + longest)) -gt "$limit" ] && break
  at=$SECONDS
  for m in "${modes[@]}"; do
    read -r _ dir given <<< "$m"
    mkdir -p "runs/$dir"
    for ((i = 0; i < 3; i++)); do
      name=${arms[$(((i + r) % 3))]}
      out="runs/$dir/larp-gpu.time_heavy_frame.$name.$r.txt"
      env -u LARP_CARD_TIMES $given timeout 600 "$(ls exes/$name/*.exe)" --ignored --nocapture --test-threads=1 "$test" < /dev/null > "$out" 2>&1 || echo "EXIT $? $out"
    done
  done
  [ $((SECONDS - at)) -gt $longest ] && longest=$((SECONDS - at))
  echo "ROUND $r $((SECONDS - at)) s, $SECONDS s in all"
done
grep -h "panicked\|test result: F\|WARN" runs/*/larp-gpu.* | sort | uniq -c | head -40
for f in runs/*/larp-gpu.*; do grep -q "test result: ok" "$f" || { echo "NOT DONE $f"; tail -20 "$f"; bad=1; }; done
exit ${bad:-0}
