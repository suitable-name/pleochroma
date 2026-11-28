#!/usr/bin/env bash
# The long tests: every test that is ignored in source for taking over a minute (or for being a
# statistical or GPU-heavy comparison), on the Linux GPU machine. Run it after
# scripts/run_all_checks.sh: it uses the same test build (scripts/check_tool.py features), so
# nothing is compiled again.
#
# Which tests: the test binaries list their ignored tests (`--ignored --list`), so the macro-made
# ones (zoning_validation's recovery matrix) are found too. Left out are the ignored tests that are
# tools, not checks: their #[ignore] reason names a manual probe, a diagnostic, a writer or printer,
# the network, a corpus folder, special hardware (CUDA), a release build or the retired beam tracer
# (scripts/check_tool.py not-checks has the rule). The list of what ran and what was left out is
# kept with the logs (selected.txt, left-out.txt).
#
# Usage (from the repository root, or with --repo):
#   bash scripts/run_tests_on_request.sh [--repo DIR] [--only TEXT] [--exclude TEXT]
#                                        [--threads N] [--timeout DURATION] [--stall SECONDS]
#                                        [--list] [--stock-driver]
#
#   --repo DIR          repository root (default: the current directory)
#   --only TEXT         run only the selected tests whose name contains TEXT (for example
#                       `colour_fit` or `recovery::`)
#   --exclude TEXT      do not run the selected tests whose name contains TEXT (for a test that
#                       is known to take hours); they are listed in excluded.txt and counted in
#                       the summary, and the round is not green while one is excluded
#   --threads N         test threads (default 4: these tests are heavy, fewer at a time finish
#                       sooner than many competing ones)
#   --timeout DURATION  hard stop (default 4h; `timeout` syntax)
#   --stall SECONDS     killed after this long without a new log line (default 3600: one long test
#                       can run for many minutes without a line)
#   --list              only list the tests that would run, and those left out
#   --stock-driver      the GPU tests use Mesa's stock shader compiler instead of the RADV
#                       scheduler workaround the app applies (scripts/radv_workaround.sh)
#
# Output: <repo>/owner-run-logs/on-request-<timestamp>/ with the logs, selected.txt,
# left-out.txt, excluded.txt, summary.md, failed.txt and stalled.txt (the tests that were running when a run
# stalled; the rest is run again). The script exits 1 when a test failed or stalled, or none ran.

set -u

REPO="$(pwd)"
ONLY=""
EXCLUDE=""
THREADS=4
TIMEOUT=4h
STALL=3600
LIST_ONLY=0
RADV=on
while [ $# -gt 0 ]; do
    case "$1" in
        --repo) REPO="$2"; shift 2 ;;
        --only) ONLY="$2"; shift 2 ;;
        --exclude) EXCLUDE="$2"; shift 2 ;;
        --threads) THREADS="$2"; shift 2 ;;
        --timeout) TIMEOUT="$2"; shift 2 ;;
        --stall) STALL="$2"; shift 2 ;;
        --list) LIST_ONLY=1; shift ;;
        --stock-driver) RADV=off; shift ;;
        -h|--help) sed -n '2,/^$/p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done

. "$REPO/scripts/lib_checks.sh"
checks_setup on-request

# The same cargo selection as run_all_checks.sh's `test` step, so its build is reused.
TEST_ARGS=(--workspace --features "$MAIN_FEATURES" --lib --bins --tests --profile quick-release)

# 1. Every ignored test of the build, by its full name.
step list-ignored cargo test "${TEST_ARGS[@]}" -- --ignored --list
sed -n 's/^\(.*\): test$/\1/p' "$OUT_DIR/list-ignored.log" | sort -u > "$OUT_DIR/ignored.txt"

# 2. Minus the tools (by function name, the last segment of the test's path), then --only.
python3 "$REPO/scripts/check_tool.py" not-checks > "$OUT_DIR/not-checks.txt"
: > "$OUT_DIR/selected.txt"
: > "$OUT_DIR/left-out.txt"
: > "$OUT_DIR/excluded.txt"
while IFS= read -r test; do
    if grep -qxF "${test##*::}" "$OUT_DIR/not-checks.txt"; then
        echo "$test" >> "$OUT_DIR/left-out.txt"
    elif [ -n "$EXCLUDE" ] && [[ "$test" == *"$EXCLUDE"* ]]; then
        echo "$test" >> "$OUT_DIR/excluded.txt"
    elif [ -z "$ONLY" ] || [[ "$test" == *"$ONLY"* ]]; then
        echo "$test" >> "$OUT_DIR/selected.txt"
    fi
done < "$OUT_DIR/ignored.txt"
mapfile -t TESTS < "$OUT_DIR/selected.txt"
echo
echo "== ${#TESTS[@]} long tests selected, $(wc -l < "$OUT_DIR/left-out.txt") ignored tools left out"
echo "| selection | - | - | ${#TESTS[@]} selected, $(wc -l < "$OUT_DIR/left-out.txt") left out (selected.txt, left-out.txt) |" >> "$SUMMARY"
if [ -s "$OUT_DIR/excluded.txt" ]; then
    # An excluded check did not run: the round says so and is not green.
    RED=1
    echo "== $(wc -l < "$OUT_DIR/excluded.txt") long tests excluded by --exclude $EXCLUDE"
    echo "| excluded | - | - | $(wc -l < "$OUT_DIR/excluded.txt") not run, --exclude $EXCLUDE (excluded.txt) |" >> "$SUMMARY"
fi

if [ "$LIST_ONLY" -eq 1 ]; then
    echo "Selected:"; sed 's/^/  /' "$OUT_DIR/selected.txt"
    echo "Left out:"; sed 's/^/  /' "$OUT_DIR/left-out.txt"
    checks_finish
fi
if [ "${#TESTS[@]}" -eq 0 ]; then
    echo "| long | - | 0 | no test selected |" >> "$SUMMARY"
    RED=1
    checks_finish
fi

# 3. All of them in one run, each by its exact name (every test binary runs the ones it has).
#
# A stall kills the run with tests still queued. The tests that were running then (the harness
# names each after 60 s, and a stall is far longer) go to stalled.txt, and what neither finished
# nor stalled runs again as long-2, long-3, ... (at most MAX_PASSES runs), so one hung test does
# not hide the results of the others.
MAX_PASSES=4
: > "$OUT_DIR/stalled.txt"
pass=1
while :; do
    name=long
    [ "$pass" -eq 1 ] || name="long-$pass"
    test_step "$name" cargo test "${TEST_ARGS[@]}" --no-fail-fast -- --ignored --exact \
        --test-threads "$THREADS" "${TESTS[@]}"
    case "$STEP_NOTE" in
        stalled*) ;;
        *) break ;;
    esac
    log="$OUT_DIR/$name.log"
    # Finished: every test with a result line. Running: named as over 60 s, without a result.
    sed -n 's/^test \(.*\) \.\.\. .*$/\1/p' "$log" | sort -u > "$OUT_DIR/finished.tmp"
    sed -n 's/^test \(.*\) has been running for over [0-9]* seconds$/\1/p' "$log" | sort -u \
        | grep -vxFf "$OUT_DIR/finished.tmp" > "$OUT_DIR/running.tmp"
    if [ ! -s "$OUT_DIR/running.tmp" ]; then
        echo "== $name: stalled with no test named as running; not run again"
        break
    fi
    cat "$OUT_DIR/running.tmp" >> "$OUT_DIR/stalled.txt"
    printf '%s\n' "${TESTS[@]}" | grep -vxFf "$OUT_DIR/finished.tmp" \
        | grep -vxFf "$OUT_DIR/stalled.txt" > "$OUT_DIR/remaining.tmp"
    mapfile -t TESTS < "$OUT_DIR/remaining.tmp"
    pass=$(( pass + 1 ))
    if [ "${#TESTS[@]}" -eq 0 ] || [ "$pass" -gt "$MAX_PASSES" ]; then
        break
    fi
    echo
    echo "== $(wc -l < "$OUT_DIR/running.tmp") test(s) stalled; ${#TESTS[@]} not yet run, run $pass follows"
done
rm -f "$OUT_DIR/finished.tmp" "$OUT_DIR/running.tmp" "$OUT_DIR/remaining.tmp"
if [ -s "$OUT_DIR/stalled.txt" ]; then
    RED=1
    echo "| stalled | - | - | $(wc -l < "$OUT_DIR/stalled.txt") test(s) were running when a run stalled (stalled.txt) |" >> "$SUMMARY"
    echo
    echo "Stalled tests:"; sed 's/^/  /' "$OUT_DIR/stalled.txt"
fi

checks_finish
