#!/usr/bin/env bash
# The test of a flight that lands under the merge, with the change and without it.
set -uo pipefail
t=list::wait_tests::a_flight_that_lands_under_the_merge_makes_no_submission_wait
one() { cargo test --locked --release -p larp-gpu --lib -- --ignored --nocapture --test-threads=1 "$t" 2>&1 | tail -30; return "${PIPESTATUS[0]}"; }
git apply --ignore-whitespace .github/perf/settle.patch || exit 1
one || { echo "FAILED with the change"; exit 1; }
for i in 1 2 3 4 5 6 7 8 9; do one > again.txt || { cat again.txt; echo "FAILED at run $i"; exit 1; }; done
sed -i 's/if !pending.iter().any(|r| r.0 < e \&\& r.1 > a \&\& !pending.closed(r)) {/if false {/' crates/larp-gpu/src/shadow.rs
grep -q 'if false {' crates/larp-gpu/src/shadow.rs || exit 1
one && { echo "PASSED without the change"; exit 1; }
echo "as wanted: red without it, green with it"
