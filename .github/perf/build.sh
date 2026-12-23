#!/usr/bin/env bash
# The heavy frame's test program of the live release (live) and of this branch (next), each in a second placing: another crate
# hash gives the same code other names, and so another order.
set -uo pipefail
triple=x86_64-pc-windows-msvc
here=$(git rev-parse HEAD) live=8a480a41f7aa120ec11f97b2e6b72e2ac152e59e
git fetch -q --depth 1 origin $live || exit 1
source_of() {
  rm -rf crates && git checkout -q "$1" -- crates Cargo.toml Cargo.lock && git apply --ignore-whitespace ../perf/scene.patch || exit 1
}
mkdir -p exes
build() {
  local name=$1 flags=$2 at=$SECONDS exe
  rm -rf "target/$triple"
  env ${flags:+RUSTFLAGS="$flags"} cargo test --locked --release --target $triple -p larp-gpu --lib --no-run > "build-$name.txt" 2>&1 || { grep -A12 '^error' "build-$name.txt"; tail -30 "build-$name.txt"; exit 1; }
  exe=$(sed -n 's/.*(\(.*deps.*\.exe\)).*/\1/p' "build-$name.txt" | tail -1 | tr '\\' '/')
  cp "$exe" "exes/$name.exe"
  echo "BUILD $name $((SECONDS - at)) s, $(stat -c %s "$exe") bytes, $(sha256sum < "$exe" | cut -c1-16)"
}
source_of $live
build live ""
build other "-Cmetadata=other"
source_of $here
build next ""
build nextother "-Cmetadata=other"
