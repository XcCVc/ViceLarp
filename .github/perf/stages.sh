#!/usr/bin/env bash
# The test of the submissions' timed stages, with the change and without its call in host.rs.
set -uo pipefail
t=list::wait_tests::the_titles_submissions_are_timed_by_stage
one() { cargo test --locked --release -p larp-gpu --lib -- --ignored --nocapture --test-threads=1 "$t" 2>&1 | tail -25; return "${PIPESTATUS[0]}"; }
one || { echo "FAILED with the change"; exit 1; }
sed -i '/fn send_late(&self, _queue/,/^    }/{/submitzones/d}' crates/larp-gpu/src/host.rs
git diff --stat
one && { echo "PASSED without the change"; exit 1; }
echo "as wanted: red without it, green with it"
