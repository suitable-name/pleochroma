#!/usr/bin/env bash
# Mutation testing with cargo-mutants: it changes the code one small way at a time (a `+` into a
# `-`, a returned value into a default, a condition negated) and runs the tests; a mutant that no
# test fails ("missed") is code that runs under a test without anything checking its result. This is
# the check that tells covered from tested. Run it after run_coverage.sh, on the logic-heavy pure
# crates first.
#
# Usage (from the repository root, or with --repo):
#   bash scripts/run_mutants.sh [--repo DIR] [--crates LIST] [--file GLOB]... [--in-diff REF]
#                               [--jobs N] [--timeout-multiplier X] [--list] [--timeout DURATION]
#                               [--stall SECONDS] [--stock-driver]
#
#   --repo DIR              repository root (default: the current directory)
#   --crates LIST           comma list of the packages (default: pleochroma-formats,
#                           pleochroma-dispatch,pleochroma-render-jobs,pleochroma-library-mirror,
#                           pleochroma-update)
#   --file GLOB             only mutate the files matching GLOB (`-f`); may be given several times.
#                           Use it, or --in-diff, for the large crates (pleochroma-cut-core,
#                           pleochroma-editor, pleochroma): a whole-crate run takes days
#   --in-diff REF           only mutate what `git diff REF` changed
#   --jobs N                mutants tested in parallel (default 2; every job is a full copy of the
#                           tree and its own build)
#   --timeout-multiplier X  a mutant's test run may take X times the unmutated run (default 3)
#   --list                  only list the mutants that would be tried
#   --timeout DURATION      hard stop per crate (default 24h; `timeout` syntax)
#   --stall SECONDS         a crate whose log gets no new line for this long is killed (default
#                           3600)
#   --stock-driver          the GPU tests use Mesa's stock shader compiler instead of the RADV
#                           scheduler workaround the app applies (scripts/radv_workaround.sh)
#
# cargo-mutants works in copies of the tree (never in place), so the gitignored design library is
# handed to the tests with PLEOCHROMA_TEST_LIBRARY when <repo>/facet_diagrams.sqlite exists.
#
# The exit code of cargo-mutants per crate: 0 every mutant caught, 2 mutants missed, 3 timeouts,
# 4 the unmutated tests already fail. Missed mutants and timeouts make the round red.
#
# Output: <repo>/owner-run-logs/mutants-<timestamp>/ with one log per crate, <crate>/mutants.out
# (cargo-mutants' own folder), missed-<crate>.txt, summary.md and, with --in-diff, diff.patch.

set -u

REPO="$(pwd)"
CRATES="pleochroma-formats,pleochroma-dispatch,pleochroma-render-jobs,pleochroma-library-mirror,pleochroma-update"
FILES=()
IN_DIFF=""
JOBS=2
MULT=3
LIST=0
TIMEOUT=24h
STALL=3600
RADV=on
while [ $# -gt 0 ]; do
    case "$1" in
        --repo) REPO="$2"; shift 2 ;;
        --crates) CRATES="$2"; shift 2 ;;
        --file) FILES+=(-f "$2"); shift 2 ;;
        --in-diff) IN_DIFF="$2"; shift 2 ;;
        --jobs) JOBS="$2"; shift 2 ;;
        --timeout-multiplier) MULT="$2"; shift 2 ;;
        --list) LIST=1; shift ;;
        --timeout) TIMEOUT="$2"; shift 2 ;;
        --stall) STALL="$2"; shift 2 ;;
        --stock-driver) RADV=off; shift ;;
        -h|--help) sed -n '2,/^$/p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done

if ! cargo mutants --version > /dev/null 2>&1; then
    echo "cargo-mutants is not available (cargo install cargo-mutants)" >&2
    exit 2
fi

. "$REPO/scripts/lib_checks.sh"
checks_setup mutants

if [ -f "$REPO/facet_diagrams.sqlite" ]; then
    export PLEOCHROMA_TEST_LIBRARY="$REPO/facet_diagrams.sqlite"
fi

EXTRA=("${FILES[@]}")
if [ -n "$IN_DIFF" ]; then
    git -C "$REPO" diff "$IN_DIFF" > "$OUT_DIR/diff.patch"
    EXTRA+=(--in-diff "$OUT_DIR/diff.patch")
fi
[ "$LIST" -eq 0 ] || EXTRA+=(--list)

IFS=',' read -r -a CRATE_LIST <<< "$CRATES"
for crate in "${CRATE_LIST[@]}"; do
    step "mutants-$crate" cargo mutants --package "$crate" --output "$OUT_DIR/$crate" \
        -j "$JOBS" --timeout-multiplier "$MULT" --no-shuffle "${EXTRA[@]}"
    # cargo-mutants exits 2 (missed) and 3 (timeouts) when it worked: the round is red then, and the
    # counts say what was found. A listing has no outcomes.
    [ "$LIST" -eq 0 ] || continue
    outcomes="$OUT_DIR/$crate/mutants.out/outcomes.json"
    if [ -f "$outcomes" ]; then
        counts=$(python3 -c '
import json, sys
d = json.load(open(sys.argv[1]))
print("{} caught, {} missed, {} timeout, {} unviable".format(
    d.get("caught", 0), d.get("missed", 0), d.get("timeout", 0), d.get("unviable", 0)))
' "$outcomes")
        echo "| mutants-$crate (outcomes) | - | - | $counts |" >> "$SUMMARY"
        missed=$(python3 -c '
import json, sys
d = json.load(open(sys.argv[1]))
print(d.get("missed", 0) + d.get("timeout", 0))
' "$outcomes")
        [ "$missed" -eq 0 ] || RED=1
    else
        echo "| mutants-$crate (outcomes) | - | - | no outcomes.json written |" >> "$SUMMARY"
        RED=1
    fi
    cp -f "$OUT_DIR/$crate/mutants.out/missed.txt" "$OUT_DIR/missed-$crate.txt" 2>/dev/null
done

checks_finish
