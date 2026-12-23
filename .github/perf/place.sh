#!/usr/bin/env bash
# Live and new, each linked four times more from the same objects in another order: how far the place of the same
# machine code moves the figures.
set -uo pipefail
. ../perf/common.sh
rustc --edition 2021 -O -o ../linkn.exe ../perf/linkn.rs || exit 1
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER="$(cygpath -w "$(cd .. && pwd)/linkn.exe")" LINKN=4
arms=()
for a in "live 52ffc3b7" "new 3030ae18"; do
  read -r name ref <<< "$a"
  export LINKN_DIR="$(cygpath -w "$PWD/linked-$name")"
  build $name $ref
  arms+=($name)
  for n in 1 2 3 4; do
    [ -f "linked-$name/$n.exe" ] || { echo "no $name-$n"; tail -20 "build-$name.txt"; exit 1; }
    mkdir -p "exes/$name-$n"; mv "linked-$name/$n.exe" "exes/$name-$n/"; arms+=($name-$n)
  done
  ls -la exes/$name*/*.exe; rm -rf "linked-$name"
done
unset LINKN_DIR
back
rounds 20 "$1" "${arms[@]}"
exit ${bad:-0}
