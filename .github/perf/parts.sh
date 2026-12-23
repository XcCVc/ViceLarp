#!/usr/bin/env bash
# The second-copy scene: what a piece that stays on the card's plan costs, by part; before c3b6b2a4, with it, and with
# its sources refreshed only where they have landed. Then the tests of both, with each.
set -uo pipefail
. ../perf/common.sh
at=093da5f9
build before $at patch=parts-before.patch
build new $at patch=parts-new.patch
build src $at patch=parts-src.patch
back
for a in before new src; do
  for t in a_flight_that_lands_under_the_plan_leaves_no_title_bytes_behind a_copy_the_card_reads_in_the_air_is_not_refreshed_between_the_ranges \
      a_flight_that_lands_under_a_dropped_plan_is_read_whole a_landing_under_the_merge_is_read_through_another_copy; do
    for n in 1 2 3; do
      "$(ls exes/$a/*.exe)" --ignored --nocapture --test-threads=1 "$t" < /dev/null > test.txt 2>&1 && said=ok || said=RED
      echo "TEST $a $t $said $(grep -m1 -A3 panicked test.txt | tr -d '\r' | tr '\n' ' ' | cut -c1-300)"
    done
  done
done
rounds 20 "$1" before new src
exit ${bad:-0}
