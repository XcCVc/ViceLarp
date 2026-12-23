#!/usr/bin/env bash
# What differs in the code of the builds of layout.txt, and where their recorders' time goes ($1 sampled rounds).
set -uo pipefail
cp -r .github/perf ../perf
here=$(git rev-parse HEAD)
rustup component add llvm-tools
tools=$(cygpath -u "$(rustc --print sysroot)")/lib/rustlib/x86_64-pc-windows-msvc/bin
export PATH="$PATH:/c/Program Files/LLVM/bin:$tools"
mapfile -t wanted < <(tr -d '\r' < ../perf/layout.txt | grep -v '^#')
mkdir -p runs code
args=()
for w in "${wanted[@]}"; do
  read -r name ref settings <<< "$w"; patch=${settings#patch=}
  git checkout -q --force "$here"; rm -f crates/larp-gpu/src/host/writers.rs
  git checkout -q "$ref" -- $(tr -d '\r' < ../perf/product.txt) || exit 1
  git apply --ignore-whitespace "../perf/$patch" || exit 1
  find crates/larp-gpu/src -name '*.rs' -exec touch {} +
  _LINK_="/MAP" cargo test --locked --release -p larp-gpu --lib --no-run > "build-$name.txt" 2>&1 || { tail -30 "build-$name.txt"; exit 1; }
  exe=$(sed -n 's/.*(\(.*deps.*\.exe\)).*/\1/p' "build-$name.txt" | tail -1 | tr '\\' '/')
  mkdir -p "exes/$name"; cp "$exe" "${exe%.exe}.pdb" "exes/$name/"
  map=$(find . -name '*.map' -newer "build-$name.txt" -o -name "$(basename "${exe%.exe}").map" | head -1); [ -n "$map" ] || map=$(ls -t $(find . -name '*.map') | head -1)
  echo "MAP $name $map"; cp "$map" "code/$name.map"; rm -f "$map"
  llvm-objdump -d --no-show-raw-insn "$exe" > "code/$name.asm"; ls -la "code/$name.asm" "code/$name.map"
  args+=("$name=code/$name.map=code/$name.asm")
done
git reset -q --hard "$here"
python ../perf/codediff.py "${args[@]}" | tee runs/codediff.txt | head -150
for ((r = 0; r < $1; r++)); do
  for ((i = 0; i < ${#wanted[@]}; i++)); do
    read -r name _ <<< "${wanted[$(((i + r) % ${#wanted[@]}))]}"
    exe=$(ls exes/$name/*.exe)
    HEAVY_SCENES=streaming HEAVY_FRAMES=2000 PERF_SAMPLE=1 timeout 600 "$exe" --ignored --nocapture --test-threads=1 list::heavy_frame_tests::time_heavy_frame < /dev/null > "runs/profiled.$name.$r.txt" 2>&1
    cat stacks-*.txt >> "stacks.$name"; rm -f stacks-* spans-*
  done
done
for w in "${wanted[@]}"; do
  read -r name _ <<< "$w"
  mv "stacks.$name" stacks-all.txt; python ../perf/profile.py "$(ls exes/$name/*.exe)" stacks-all.txt > "runs/profile.$name.txt"; rm -f stacks-* spans-*
done
