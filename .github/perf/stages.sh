#!/usr/bin/env bash
# The landing tests at each commit, ten times at the last, then with each change taken away.
set -uo pipefail
S=crates/larp-gpu/src
line=the_titles_submissions_are_timed_by_stage
dropped=a_flight_that_lands_under_a_dropped_plan_is_read_whole
under=a_flight_that_lands_under_the_plan_leaves_no_title_bytes_behind
merge=a_flight_that_lands_under_the_merge_makes_no_submission_wait
other=a_landing_under_the_merge_is_read_through_another_copy
bad=0
one() { cargo test --locked --release -p larp-gpu --lib -- --ignored --nocapture --test-threads=1 "list::wait_tests::$1" > one.txt 2>&1; }
# want <green|red> <what> <test>
want() {
  if one "$3"; then got=green; else got=red; fi
  grep -q "1 passed\|1 failed" one.txt || got="no result"
  [ "$got" = "$1" ] && ok="as wanted" || { ok="NOT AS WANTED"; bad=1; }
  echo "RESULT $ok: $got, $2, $3"
  grep -A3 "panicked at" one.txt | grep -v "^note\|^--" | head -8
  grep "skipped" one.txt
  [ "$got" = "no result" ] && tail -40 one.txt
}
at() { git checkout -q --force "$1" -- crates && find $S -name '*.rs' -exec touch {} +; }
off() { at d0d699d7 && git apply --whitespace=nowarn ".github/perf/off/$1.patch" && find $S -name '*.rs' -exec touch {} + || { echo "RESULT NOT AS WANTED: $1 does not apply"; bad=1; }; }
at 0a996e45; want green "the timed line's commit" $line
at 6de5ad8d; for t in $line $dropped; do want green "the second asking's commit" $t; done
at c3b6b2a4; for t in $dropped $under; do want green "the source's commit" $t; done
at d0d699d7; for i in 1 2 3 4 5 6 7 8 9 10; do for t in $dropped $under $merge $other; do want green "all, run $i" $t; done; done
want green "all" $line; grep "settled for" one.txt | tail -1
off again-landed; for t in $dropped $other; do want red "neither asking (the race fix as it was)" $t; done
off again; want red "without the asking after a dropped plan" $dropped; want green "without the asking after a dropped plan" $other
off landed; want green "without the asking after the merge" $other
off source; want red "without the source's refresh" $under
off settle-again; want red "the settle, no asking after a dropped plan (the release)" $dropped; want red "the settle (the release; red for the settle it counts, not for the bytes)" $other
at HEAD
cargo test --locked --release -p larp-gpu --lib > whole.txt 2>&1 || { tail -60 whole.txt; echo "RESULT NOT AS WANTED: the crate's tests"; bad=1; }
grep "test result" whole.txt
exit $bad
