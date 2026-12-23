#!/usr/bin/env bash
# What the shipped build (ci.yml's "Build release binary") takes and weighs without and with codegen-units = 1 in
# Cargo.toml: from nothing, and with the dependencies kept as CI's cache keeps them.
set -uo pipefail
git clean -fdq crates apps; git checkout -q --force --detach 8a480a41 || exit 1
export LARP_BUILD=2.0.0-amd LARP_BUILD_SHA=$(git rev-parse HEAD) LARP_BUILD_TIME=$(git show -s --format=%ct HEAD)
members=$(cargo metadata --no-deps --format-version 1 --locked | python -c "import json,sys; print(' '.join('-p '+p['name'] for p in json.load(sys.stdin)['packages']))")
mkdir -p ../kept; [ -d target/shader-replace ] && cp -r target/shader-replace ../kept/; ls target 2>/dev/null
one() { # <without|with> <cold|kept>
  git checkout -q -- Cargo.toml
  [ "$1" = with ] && sed -i 's/^lto = "thin"\(\r\?\)$/lto = "thin"\1\ncodegen-units = 1\1/' Cargo.toml
  rm -rf target
  if [ "$2" = kept ]; then mv "../kept/$1" target || exit 1; cargo clean --release $members 2>&1 | tail -1; fi
  mkdir -p target; [ -d ../kept/shader-replace ] && { rm -rf target/shader-replace; cp -r ../kept/shader-replace target/; find target/shader-replace -type f -exec touch {} +; }
  local at=$SECONDS
  cargo build --locked --release -p larp -p larpcity-launcher > build.txt 2>&1 || { tail -30 build.txt; exit 1; }
  echo "SHIPPED $1 $2: $((SECONDS - at)) s, $(grep -c Compiling build.txt) crates compiled, larp.exe $(stat -c %s target/release/larp.exe), vicelarp.exe $(stat -c %s target/release/vicelarp.exe) bytes; $(grep -c '^codegen-units = 1' Cargo.toml) line"
  [ -d ../kept/shader-replace ] || cp -r target/shader-replace ../kept/ 2>/dev/null
  rm -rf "../kept/$1"; mv target "../kept/$1"
}
one without cold; one with cold; one without kept; one with kept; one with kept; one without kept
mkdir -p runs; echo done > runs/done.txt; git checkout -q -- Cargo.toml
