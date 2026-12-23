#!/usr/bin/env bash
# The heavy frame's test program for any x64 processor (live) and for x86-64-v3 (v3: AVX2, BMI2, FMA, MOVBE), each in a second
# placing: another crate hash gives the same code other names, and so another order. v3 counts only where both beat both.
set -uo pipefail
triple=x86_64-pc-windows-msvc
git apply --ignore-whitespace ../perf/scene.patch || exit 1
mkdir -p exes
build() {
  local name=$1 flags=$2 at=$SECONDS exe
  rm -rf "target/$triple"
  env ${flags:+RUSTFLAGS="$flags"} cargo test --locked --release --target $triple -p larp-gpu --lib --no-run > "build-$name.txt" 2>&1 || { grep -A12 '^error' "build-$name.txt"; tail -30 "build-$name.txt"; exit 1; }
  exe=$(sed -n 's/.*(\(.*deps.*\.exe\)).*/\1/p' "build-$name.txt" | tail -1 | tr '\\' '/')
  cp "$exe" "exes/$name.exe"
  echo "BUILD $name $((SECONDS - at)) s, $(stat -c %s "$exe") bytes, $(sha256sum < "$exe" | cut -c1-16)"
}
build live ""
build other "-Cmetadata=other"
build v3 "-Ctarget-cpu=x86-64-v3"
build v3other "-Ctarget-cpu=x86-64-v3 -Cmetadata=other"
