#!/usr/bin/env bash
# rounds.sh <part> <seconds>: the lines of modes.txt for the part, the four programs in turn.
set -uo pipefail
part=$1 limit=$2 longest=0 bad=0
test=list::heavy_frame_tests::time_heavy_frame
arms=(live next other nextother)
mapfile -t modes < <(tr -d '\r' < .github/perf/modes.txt | grep "^$part ")
for ((r = 0; r < 40; r++)); do
  [ $((SECONDS + longest)) -gt "$limit" ] && break
  at=$SECONDS
  for m in "${modes[@]}"; do
    read -r _ dir given <<< "$m"
    mkdir -p "runs/$dir"
    for ((i = 0; i < ${#arms[@]}; i++)); do
      name=${arms[$(((i + r) % ${#arms[@]}))]}
      out="runs/$dir/larp-gpu.time_heavy_frame.$name.$r.txt"
      env $given timeout 600 "exes/$name.exe" --ignored --nocapture --test-threads=1 "$test" < /dev/null > "$out" 2>&1 || echo "EXIT $? $out"
    done
  done
  [ $((SECONDS - at)) -gt $longest ] && longest=$((SECONDS - at))
  echo "ROUND $r $((SECONDS - at)) s, $SECONDS s in all"
done
for f in runs/*/larp-gpu.*; do grep -q "test result: ok" "$f" || { echo "NOT DONE $f"; tail -20 "$f"; bad=1; }; done
exit $bad
