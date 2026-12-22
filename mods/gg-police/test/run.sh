#!/usr/bin/env bash
# The GG Police tests without Windows: GG-Police.asi in a made-up world (host.cpp, world.h, stops_test.h, with GG Extras'
# fakehook.cpp as its ViceHook), run under Wine twice: against stock Kerosene (no bridge) and against a Kerosene with the LarpCity bridge
# (GG Extras' fakekerosene.cpp, loaded as Kerosene.asi).
#   bash mods/gg-police/test/run.sh [build folder]
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-build-mingw}"
mkdir -p "$out/test"
mingw="x86_64-w64-mingw32-g++"
bash build-mingw.sh "$out" >/dev/null
$mingw -std=c++17 -O2 -Wall -Wextra -shared -static ../gg-extras/test/fakehook.cpp -o "$out/test/ViceHook.dll"
$mingw -std=c++17 -O2 -Wall -Wextra -shared -static -I../gg-extras -I../gg-extras/third_party \
  ../gg-extras/test/fakekerosene.cpp -o "$out/test/Kerosene.asi"
$mingw -std=c++17 -O2 -Wall -Wextra -static -I../gg-extras -I../gg-extras/third_party -I../../include test/host.cpp \
  -o "$out/test/host.exe"
run="${WINE:-wine}"
case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*) run="" ;; esac
if [ -n "$run" ] && ! command -v "$run" >/dev/null; then
    echo "Built; Wine is not here, so the Windows tests were not run."
    exit 0
fi
export WINEDEBUG="${WINEDEBUG:--all}"
show() { grep -v '^ok' || true; }
$run "$out/test/host.exe" "$out/test" "$out/GG-Police.asi" | show
$run "$out/test/host.exe" "$out/test" "$out/GG-Police.asi" bridge | show
