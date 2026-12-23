#!/usr/bin/env bash
# The two-copy tests over memory the title wrote before ($1: which part).
set -uo pipefail
S=crates/larp-gpu/src; R=d0d699d7; A=6de5ad8d
dropped=a_flight_that_lands_under_a_dropped_plan_is_read_whole
under=a_flight_that_lands_under_the_plan_leaves_no_title_bytes_behind
merge=a_flight_that_lands_under_the_merge_makes_no_submission_wait
other=a_landing_under_the_merge_is_read_through_another_copy
bad=0
one() { cargo test --locked --release -p larp-gpu --lib -- --ignored --nocapture --test-threads=1 "list::wait_tests::$1" > one.txt 2>&1; }
want() {
  if one "$3"; then got=green; else got=red; fi
  grep -q "1 passed\|1 failed" one.txt || got="no result"
  [ "$got" = "$1" ] && ok="as wanted" || { ok="NOT AS WANTED"; bad=1; }
  echo "RESULT $ok: $got, $2, $3"
  grep -A3 "panicked at" one.txt | grep "left\|right\|did not\|waited" | head -4
  grep "skipped" one.txt
  [ "$got" = "no result" ] && tail -40 one.txt
}
at() { git checkout -q --force "$1" -- crates && cp .github/perf/off/wait_tests.txt $S/list/wait_tests.rs && find $S -name '*.rs' -exec touch {} +; }
off() { at $R; git apply --whitespace=nowarn ".github/perf/off/$1.patch" && find $S -name '*.rs' -exec touch {} + || { echo "RESULT NOT AS WANTED: $1 does not apply"; bad=1; }; }
case $1 in
1) off settle-again; want red "the release: settle, nothing asked after a dropped plan" $dropped; want red "the release (red for the settle it counts, not for the bytes)" $other
   off again; want red "all but the asking after a dropped plan" $dropped; want green "all but the asking after a dropped plan" $other;;
2) off again-landed; want red "neither asking (7b2946bd)" $dropped; want red "neither asking (7b2946bd)" $other
   off landed; want green "all but the asking after the merge" $other;;
3) at $A; want green "the second asking's commit alone" $dropped
   at $R; for i in 1 2 3 4 5 6 7 8 9 10; do for t in $dropped $under $merge $other; do want green "all, run $i" $t; done; done;;
4) off source; want red "all but the source's refresh" $under; want green "all but the source's refresh" $dropped;;
esac
exit $bad
