#!/usr/bin/env bash
# Builds the test programs of $2... in the release profile under the build setting $1, and says
# how long it took. The programs go to exes/$1/.
set -uo pipefail
v=$1; shift
unset RUSTFLAGS CARGO_PROFILE_RELEASE_LTO CARGO_PROFILE_RELEASE_CODEGEN_UNITS
for s in ${v//-/ }; do
  case $s in
    base) ;;
    cgu1) export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 ;;
    fat) export CARGO_PROFILE_RELEASE_LTO=fat ;;
    v2) export RUSTFLAGS="-Ctarget-cpu=x86-64-v2" ;;
    v3) export RUSTFLAGS="-Ctarget-cpu=x86-64-v3" ;;
    *) echo "unknown setting $s"; exit 1 ;;
  esac
done
export CARGO_TARGET_DIR="$PWD/target-$v"
mkdir -p "exes/$v"
for p in "$@"; do
  at=$(date +%s)
  cargo test --locked --release -p "$p" --lib --no-run 2>&1 | tee "exes/$v/build-$p.txt" | tail -3
  exe=$(sed -n 's/.*(\(.*deps.*\.exe\)).*/\1/p' "exes/$v/build-$p.txt" | tail -1 | tr '\\' '/')
  cp "$exe" "exes/$v/$p.exe"
  echo "BUILD $v $p $(($(date +%s) - at)) s, $(stat -c %s "exes/$v/$p.exe") bytes" | tee -a builds.txt
done
