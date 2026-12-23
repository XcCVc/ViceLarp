#!/usr/bin/env bash
# The heavy frame's test program: base, base again, one that counts, and two built with what the counting one saw:
# onn on none and tenth, ont on title300 and title1000. A scene is judged by the one that did not see it.
set -uo pipefail
test=list::heavy_frame_tests::time_heavy_frame
triple=x86_64-pc-windows-msvc
root=$(cygpath -m "$PWD")
rustup component add llvm-tools || exit 1
profdata=$(ls "$(rustc --print sysroot | tr '\\' '/')"/lib/rustlib/$triple/bin/llvm-profdata.exe) || exit 1
git apply --ignore-whitespace ../perf/scene.patch || exit 1
mkdir -p exes profiles
build() {
  local name=$1 flags=$2 at=$SECONDS exe
  # One set of flags on the disk at a time.
  [ "$name" = again ] || rm -rf "target/$triple"
  find crates/larp-gpu/src -name '*.rs' -exec touch {} +
  env ${flags:+RUSTFLAGS="$flags"} cargo test --locked --release --target $triple -p larp-gpu --lib --no-run > "build-$name.txt" 2>&1 || { grep -A12 '^error' "build-$name.txt"; tail -30 "build-$name.txt"; exit 1; }
  exe=$(sed -n 's/.*(\(.*deps.*\.exe\)).*/\1/p' "build-$name.txt" | tail -1 | tr '\\' '/')
  cp "$exe" "exes/$name.exe"
  grep -i "warning.*prof\|hash mismatch" "build-$name.txt" | sort | uniq -c | head
  echo "BUILD $name $((SECONDS - at)) s, $(stat -c %s "$exe") bytes"
}
train() {
  local name=$1 part given; shift
  mkdir -p "raw-$name"
  for part in "$@"; do
    given=$(tr -d '\r' < ../perf/modes.txt | awk -v p="$part-free" '$2 == p { $1 = $2 = ""; print }')
    env $given LLVM_PROFILE_FILE="$root/raw-$name/%p.profraw" timeout 1200 exes/count.exe --ignored --nocapture --test-threads=1 "$test" < /dev/null > "train-$name-$part.txt" 2>&1 || { tail -20 "train-$name-$part.txt"; exit 1; }
    grep "the whole frame\|test result" "train-$name-$part.txt" | cut -c1-90
  done
  ls -l "raw-$name"
  "$profdata" merge -o "profiles/$name.profdata" raw-$name/*.profraw || exit 1
  "$profdata" show "profiles/$name.profdata" | head -12
}
build live ""
build again ""
build count "-Cprofile-generate=$root/raw"
train onn none tenth
train ont title300 title1000
build onn "-Cprofile-use=$root/profiles/onn.profdata"
build ont "-Cprofile-use=$root/profiles/ont.profdata"
rm exes/count.exe
