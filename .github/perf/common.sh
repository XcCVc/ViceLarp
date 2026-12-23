# Sourced from outside the tree. build <name> <commit> [setting=value ...]: that commit's whole tree with scene.patch
# over it, its test program in exes/<name>/. A setting patch=<file> is put over it as well.
here=$(git rev-parse HEAD)
test=list::heavy_frame_tests::time_heavy_frame
build() {
  local name=$1 ref=$2 patch= given=(); shift 2
  for s in "$@"; do [[ $s == patch=* ]] && patch=${s#patch=} || given+=("$s"); done
  git clean -fdq crates
  git checkout -q --force --detach "$ref" && git apply --ignore-whitespace ../perf/scene.patch || exit 1
  [ -z "$patch" ] || git apply --ignore-whitespace "../perf/$patch" || exit 1
  echo "ARM $name $(git rev-parse --short=8 HEAD) ${given[*]} $patch"
  find crates/larp-gpu/src -name '*.rs' -exec touch {} +
  local at=$SECONDS
  env "${given[@]}" cargo test --locked --release -p larp-gpu --lib --no-run > "build-$name.txt" 2>&1 || { grep -A12 '^error' "build-$name.txt"; tail -20 "build-$name.txt"; exit 1; }
  exe=$(sed -n 's/.*(\(.*deps.*\.exe\)).*/\1/p' "build-$name.txt" | tail -1 | tr '\\' '/')
  mkdir -p "exes/$name"; cp "$exe" "${exe%.exe}.pdb" "exes/$name/"
  echo "BUILD $name $((SECONDS - at)) s, $(stat -c %s "$exe") bytes"
}
back() { git clean -fdq crates; git checkout -q --force --detach "$here"; }
# rounds <most> <seconds> <arm> ...: the lines of modes.txt for $part, the arms in turn, as many rounds as end in time.
rounds() {
  local most=$1 limit=$2 longest=0 at r i name; shift 2; local arms=("$@")
  mapfile -t modes < <(tr -d '\r' < ../perf/modes.txt | grep "^$part ")
  for ((r = 0; r < most; r++)); do
    [ $((SECONDS + longest)) -gt "$limit" ] && break
    at=$SECONDS
    for m in "${modes[@]}"; do
      read -r _ dir given <<< "$m"
      mkdir -p "runs/$dir"
      for ((i = 0; i < ${#arms[@]}; i++)); do
        name=${arms[$(((i + r) % ${#arms[@]}))]}
        out="runs/$dir/larp-gpu.time_heavy_frame.$name.$r.txt"
        env -u LARP_CARD_TIMES $given timeout 600 "$(ls exes/$name/*.exe)" --ignored --nocapture --test-threads=1 "$test" < /dev/null > "$out" 2>&1 || echo "EXIT $? $out"
      done
    done
    [ $((SECONDS - at)) -gt $longest ] && longest=$((SECONDS - at))
    echo "ROUND $r $((SECONDS - at)) s, $SECONDS s in all"
  done
  grep -h "panicked\|test result: F\|WARN" runs/*/larp-gpu.* | sort | uniq -c | head -40
  for f in runs/*/larp-gpu.*; do grep -q "test result: ok" "$f" || { echo "NOT DONE $f"; tail -20 "$f"; bad=1; }; done
}
