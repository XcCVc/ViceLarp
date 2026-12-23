#!/usr/bin/env bash
# One changed build setting: new with codegen-units = 1, against new and against live built twice.
set -uo pipefail
. ../perf/common.sh
build live 52ffc3b7
build again 52ffc3b7
build new 3030ae18
build new1 3030ae18 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
back
rounds 20 "$1" live again new new1
exit ${bad:-0}
