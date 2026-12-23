#!/usr/bin/env bash
# The machine code of the builds, and where the recorders of the first and the last but one spend their time.
set -uo pipefail
. ../perf/common.sh
rustup component add llvm-tools
export PATH="$PATH:/c/Program Files/LLVM/bin:$(cygpath -u "$(rustc --print sysroot)")/lib/rustlib/x86_64-pc-windows-msvc/bin"
mkdir -p runs
one() {
  export _LINK_="-MAP"
  build "$@"
  unset _LINK_
  local map; map=$(ls -t $(find target -name '*.map') | head -1); echo "MAP $map"
  gzip -c "$map" > "runs/$1.map.gz"; rm -f "$map"
  llvm-objdump -d --no-show-raw-insn "$exe" | gzip -3 > "runs/$1.asm.gz"; ls -la "runs/$1.asm.gz"
}
one live 52ffc3b7
one times afe26727
one items 8edfe372
one line b236a3b5
one new 3030ae18
one new1 3030ae18 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
back
for r in 0 1 2; do for name in live new new1; do
  HEAVY_SCENES=streaming,objects HEAVY_FRAMES=1500 PERF_SAMPLE=1 timeout 600 "$(ls exes/$name/*.exe)" --ignored --nocapture --test-threads=1 "$test" < /dev/null > "runs/sampled.$name.$r.txt" 2>&1
  cat stacks-*.txt >> "runs/$name.stacks"; rm -f stacks-* spans-*
done; done
for name in live new new1; do
  cp "runs/$name.stacks" stacks-all.txt; python ../perf/profile.py "$(ls exes/$name/*.exe)" stacks-all.txt > "runs/profile.$name.txt"; rm -f stacks-all.txt spans-*
  gzip -f "runs/$name.stacks"
done
