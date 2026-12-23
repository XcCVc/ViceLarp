#!/usr/bin/env bash
# The second-copy scene before c3b6b2a4 and with it, by the card copy's parts, the asking's parts and the submission's stages.
set -uo pipefail
. ../perf/common.sh
at=093da5f9
build before $at patch=asks-before.patch
build new $at patch=asks-new.patch
back
rounds 14 "$1" before new
exit ${bad:-0}
