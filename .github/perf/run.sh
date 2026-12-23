#!/usr/bin/env bash
# Runs the measurements named in the file $1 ("crate function" a line), $2 rounds, one process each,
# the build settings $3... in turn within each round, the order turned round to round.
set -uo pipefail
names=$1; rounds=$2; shift 2
all=("$@"); n=${#all[@]}
mkdir -p runs
for ((r = 0; r < rounds; r++)); do
  while read -r crate name; do
    [ -n "$crate" ] || continue
    test=$("exes/${all[0]}/$crate.exe" --ignored --list 2>/dev/null | tr -d '\r' | sed -n 's/: test$//p' | grep -E "(^|::)$name\$" | head -1)
    [ -n "$test" ] || { echo "NO TEST $crate $name"; continue; }
    for ((i = 0; i < n; i++)); do
      v=${all[$(((i + r) % n))]}
      out="runs/$crate.${test//::/.}.$v.$r.txt"
      timeout 240 "exes/$v/$crate.exe" --ignored --exact --nocapture --test-threads=1 "$test" < /dev/null > "$out" 2>&1 || echo "EXIT $? $out"
    done
  done < <(tr -d '\r' < "$names")
done
