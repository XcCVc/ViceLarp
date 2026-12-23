#!/usr/bin/env bash
# 3030ae18 with the shipped setting and with one codegen unit, each linked four times more from the same objects in
# another order: whether the long frames are the setting's or the place's.
set -uo pipefail
. ../perf/common.sh
rustc --edition 2021 -O -o ../linkn.exe ../perf/linkn.rs || exit 1
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER="$(cygpath -w "$(cd .. && pwd)/linkn.exe")" LINKN=4
for a in "new" "new1 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1"; do
  read -r name setting <<< "$a"
  export LINKN_DIR="$(cygpath -w "$PWD/linked-$name")"
  build $name 3030ae18 $setting
  grep -h "linkn:" "build-$name.txt"
  for n in 1 2 3 4; do
    [ -f "linked-$name/$n.exe" ] || { echo "no $name-$n"; tail -20 "build-$name.txt"; exit 1; }
    mkdir -p "exes/$name-$n"; mv "linked-$name/$n.exe" "exes/$name-$n/"
  done
  rm -rf "linked-$name"
done
unset LINKN_DIR
back
rounds 40 "$1" new new1 new-1 new1-1 new-2 new1-2 new-3 new1-3 new-4 new1-4
exit ${bad:-0}
