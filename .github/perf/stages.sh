#!/usr/bin/env bash
# The tests of title bytes put in beside flights: green with the changes, each red without its own; then the crate's
# tests with all of them.
set -uo pipefail
S=crates/larp-gpu/src
one() { cargo test --locked --release -p larp-gpu --lib -- --ignored --nocapture --test-threads=1 "list::wait_tests::$1" 2>&1 | tail -30; return "${PIPESTATUS[0]}"; }
git apply --ignore-whitespace .github/perf/all.patch || exit 1
land=a_flight_that_lands_under_the_merge_makes_no_submission_wait
note=the_titles_bytes_under_a_flight_are_put_in_once_for_each_write
line=the_titles_submissions_are_timed_by_stage
for t in $land $note $line; do one $t || { echo "FAILED with the change: $t"; exit 1; }; done
for i in 1 2 3 4 5; do for t in $land $note; do one $t > again.txt || { cat again.txt; echo "FAILED at run $i: $t"; exit 1; }; done; done
cargo test --locked --release -p larp-gpu --lib > whole.txt 2>&1 || { tail -60 whole.txt; echo "FAILED: the crate's tests"; bad=1; }
grep "test result" whole.txt
cp $S/shadow.rs kept.rs
sed -i 's/if !pending.iter().any(|r| r.0 < e \&\& r.1 > a \&\& !pending.closed(r)) {/if false {/' $S/shadow.rs
cmp -s $S/shadow.rs kept.rs && exit 1
one $land && { echo "PASSED without the change: $land"; exit 1; }
cp kept.rs $S/shadow.rs; touch $S/shadow.rs
sed -i 's/            old \&\& write > last$/            old/' $S/shadow.rs
cmp -s $S/shadow.rs kept.rs && exit 1
one $note && { echo "PASSED without the change: $note"; exit 1; }
echo "as wanted: red without them, green with them"
exit ${bad:-0}
