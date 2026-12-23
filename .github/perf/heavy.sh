#!/usr/bin/env bash
# Builds the test programs of the commits in compare.txt ("name commit [setting=value ...]" a line; HEAD: this one) and
# runs the measurements of names-now.txt on them in turn, $1 rounds. With a file named "profile" the last round of
# the heavy frame is sampled as well.
set -uo pipefail
rounds=$1
cp -r .github/perf ../perf
here=$(git rev-parse HEAD)
mapfile -t wanted < <(tr -d '\r' < ../perf/compare.txt | grep -v '^#')
for w in "${wanted[@]}"; do
  # ("patch=<file>": over that commit's product files.)
  read -r name ref settings <<< "$w"
  patch=
  [[ $settings == patch=* ]] && { patch=${settings#patch=}; settings=; }
  [ "$ref" = HEAD ] && ref=$here
  # The tests are this commit's for all: only the product's files are that commit's.
  git checkout -q --force "$here"
  git checkout -q "$ref" -- $(tr -d '\r' < ../perf/product.txt) || exit 1
  [ -z "$patch" ] || git apply --ignore-whitespace "../perf/$patch" || exit 1
  find crates/larp-gpu/src -name '*.rs' -exec touch {} +
  for p in $(tr -d '\r' < ../perf/names-now.txt | cut -d' ' -f1 | sort -u); do
    at=$(date +%s)
    env $settings cargo test --locked --release -p "$p" --lib --no-run > "build-$name-$p.txt" 2>&1 || { grep -A12 '^error' "build-$name-$p.txt"; exit 1; }
    exe=$(sed -n 's/.*(\(.*deps.*\.exe\)).*/\1/p' "build-$name-$p.txt" | tail -1 | tr '\\' '/')
    mkdir -p "exes/$name/$p"; cp "$exe" "${exe%.exe}.pdb" "exes/$name/$p/"
    echo "BUILD $name $p $(($(date +%s) - at)) s"
  done
done
git reset -q --hard "$here"
mkdir -p runs
for ((r = 0; r < rounds; r++)); do
  while read -r p test; do
    [ -n "$p" ] || continue
    for ((i = 0; i < ${#wanted[@]}; i++)); do
      read -r name _ <<< "${wanted[$(((i + r) % ${#wanted[@]}))]}"
      [ "$r" -gt 0 ] && [[ $test == *binds_what* ]] && continue
      exe=$(ls exes/$name/$p/*.exe)
      out="runs/$p.${test##*::}.$name.$r.txt"
      timeout 400 "$exe" --ignored --nocapture --test-threads=1 "$test" < /dev/null > "$out" 2>&1 || echo "EXIT $? $out"
    done
  done < <(tr -d '\r' < ../perf/names-now.txt)
done
if [ -f ../perf/profile ]; then
  export PATH="$PATH:/c/Program Files/LLVM/bin"
  for w in "${wanted[@]}"; do
    read -r name _ <<< "$w"
    exe=$(ls exes/$name/larp-gpu/*.exe)
    PERF_SAMPLE=1 timeout 400 "$exe" --ignored --nocapture --test-threads=1 "$(tr -d '\r' < ../perf/profile)" < /dev/null > "runs/profiled.$name.txt" 2>&1
    rm -f spans-*
    for s in stacks-*.txt; do python ../perf/profile.py "$exe" "$s" > "runs/profile.$name.${s#stacks-}"; done
    for s in spans-*.txt; do mv $s "runs/spans.$name.${s#spans-}"; done; rm -f stacks-*
  done
fi
python ../perf/table.py runs | tee runs/table.txt
grep -h "COMMANDS\|panicked\|test result: F\|WARN" runs/larp-gpu.* | sort | uniq -c | head -100
# Red if a run did not end, or a test failed; not for anything else.
for f in runs/larp-gpu.*; do grep -q "test result: ok" "$f" || { echo "NOT DONE $f"; tail -20 "$f"; bad=1; }; done
exit ${bad:-0}
