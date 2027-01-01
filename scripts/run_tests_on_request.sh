#!/usr/bin/env bash
# The long tests: every test that is ignored in source for taking over a minute (or for being a
# statistical or GPU-heavy comparison), on the Linux GPU machine. Run it after
# scripts/run_all_checks.sh: it uses the same test build (scripts/check_tool.py features), so
# nothing is compiled again.
#
# Which tests: the test binaries list their ignored tests (`--ignored --list`), so the macro-made
# ones (zoning_validation's recovery matrix) are found too. Left out are the ignored tests that are
# tools, not checks: their #[ignore] reason names a manual probe, a diagnostic, a writer or printer,
# the network, a corpus folder, special hardware (CUDA), or a release build
# (scripts/check_tool.py select has the rule). A test is told apart by package, target and full
# path, so a tool never takes a check of the same name with it, and each test binary gets its own
# names (scripts/check_tool.py runner). The list of what ran and what was left out is kept with
# the logs (selected.txt, left-out.txt; a test whose reason cannot be told goes to
# ambiguous.txt and makes the round red).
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
TEST_ARGS=("${BUILD_ARGS[@]}" --lib --bins --tests)

# 1. Every ignored test of the build, by its target and full name.
check_runner -
step list-ignored env "$RUNNER_ENV" cargo test "${TEST_ARGS[@]}" -- --ignored --list

# 2. Minus the tools, then --exclude and --only.
: > "$OUT_DIR/selected.txt"
: > "$OUT_DIR/left-out.txt"
: > "$OUT_DIR/excluded.txt"
if ! python3 "$REPO/scripts/check_tool.py" select "$OUT_DIR/list-ignored.log" "$OUT_DIR" \
    --only "$ONLY" --exclude "$EXCLUDE"; then
    RED=1
    echo "| selection | 1 | - | tests that cannot be told to be checks or tools (ambiguous.txt) |" >> "$SUMMARY"
fi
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

# 3. All of them in one run, each test binary with the exact names of its own tests.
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
    check_runner "$OUT_DIR/plan.json"
    test_step "$name" env "$RUNNER_ENV" cargo test "${TEST_ARGS[@]}" --no-fail-fast -- \
        --ignored --test-threads "$THREADS"
    case "$STEP_NOTE" in
        stalled*) ;;
        *) break ;;
    esac
    # Finished: every test with a result line. Running: named as over 60 s, without a result.
    # Both leave the plan; 0 is left when no test was named as running.
    left=$(python3 "$REPO/scripts/check_tool.py" remaining "$OUT_DIR" "$OUT_DIR/$name.log") || break
    pass=$(( pass + 1 ))
    if [ "$left" -eq 0 ] || [ "$pass" -gt "$MAX_PASSES" ]; then
        echo "== $name: stalled; not run again"
        break
    fi
    echo
    echo "== $name stalled; $left not yet run, run $pass follows"
done
if [ -s "$OUT_DIR/stalled.txt" ]; then
    RED=1
    echo "| stalled | - | - | $(wc -l < "$OUT_DIR/stalled.txt") test(s) were running when a run stalled (stalled.txt) |" >> "$SUMMARY"
    echo
    echo "Stalled tests:"; sed 's/^/  /' "$OUT_DIR/stalled.txt"
fi

checks_finish
