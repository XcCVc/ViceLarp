#!/usr/bin/env bash
# The two commits as they are: the timed line by itself, then the landing under the merge, with it and without.
set -uo pipefail
S=crates/larp-gpu/src
one() { cargo test --locked --release -p larp-gpu --lib -- --ignored --nocapture --test-threads=1 "list::wait_tests::$1" 2>&1 | tail -30; return "${PIPESTATUS[0]}"; }
land=a_flight_that_lands_under_the_merge_makes_no_submission_wait
line=the_titles_submissions_are_timed_by_stage
at() { git checkout -q --force "$1" && find $S -name '*.rs' -exec touch {} +; }
at 0a996e45a236750c73b0ac33da8ba5e1e2aafcab
one $line || { echo "FAILED: the timed line"; exit 1; }
at 7b2946bd1e8d48252b45cbddb0ee064fa9c8204c
one $line || { echo "FAILED: the timed line, with the fix"; exit 1; }
for i in 1 2 3 4 5 6 7 8 9 10; do one $land > again.txt || { cat again.txt; echo "FAILED at run $i: $land"; exit 1; }; done
tail -12 again.txt
cargo test --locked --release -p larp-gpu --lib > whole.txt 2>&1 || { tail -60 whole.txt; echo "FAILED: the crate's tests"; bad=1; }
grep "test result" whole.txt
sed -i 's/if !pending.iter().any(|r| r.0 < e \&\& r.1 > a \&\& !pending.closed(r)) {/if false {/' $S/shadow.rs
grep -q 'if false {' $S/shadow.rs || exit 1
one $land && { echo "PASSED without the change: $land"; exit 1; }
echo "as wanted: red without it, green with it"
exit ${bad:-0}
