#!/usr/bin/env bash
# The run records of the worker's evidence ledger: for every package, target and feature set
# that a reviewed record names, one listing and one run, saved with the header lines that the
# sign-off test reads (crates/pleochroma-rules/src/evidence/README.md).
#
# Usage (from the repository root):
#   bash scripts/worker_evidence_runs.sh [--coverage] [--toolchain NAME]
#
#   --coverage        also build each configuration instrumented (cargo-llvm-cov) and write the
#                     coverage rows of reached.tsv; rows of other kinds in it are kept
#   --toolchain NAME  run cargo as `cargo +NAME`
#
# The environment reaches the tests: PLEOCHROMA_REQUIRE_GPU=1 makes a missing graphics card a
# failure. Output: apps/pleochroma-worker/tests/worker_evidence/runs/ (old *.txt files are
# removed first) and, with --coverage, reached.tsv beside it. Cargo's messages go to
# owner-run-logs/worker-evidence/. Exits 1 when a command failed; the files are written anyway.

set -u

REPO="$(pwd)"
COVERAGE=0
TOOLCHAIN=""
while [ $# -gt 0 ]; do
    case "$1" in
        --coverage) COVERAGE=1; shift ;;
        --toolchain) TOOLCHAIN="$2"; shift 2 ;;
        -h|--help) sed -n '2,/^$/p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done

LEDGER="$REPO/apps/pleochroma-worker/tests/worker_evidence"
if [ ! -d "$LEDGER/records" ]; then
    echo "run this from the repository root" >&2
    exit 2
fi
. "$REPO/scripts/fresh_sources.sh"
fresh_sources

CARGO=(cargo)
[ -z "$TOOLCHAIN" ] || CARGO=(cargo "+$TOOLCHAIN")
RUNS="$LEDGER/runs"
LOGS="$REPO/owner-run-logs/worker-evidence"
mkdir -p "$RUNS" "$LOGS"
rm -f "$RUNS"/*.txt "$LOGS"/*.log "$LOGS"/*.lcov "$LOGS"/coverage-rows.tsv

# Package, target and features of the reviewed records, one configuration a line.
CONFIGS="$(awk -F'\t' '$13 == "reviewed" { print $3 "\t" $4 "\t" $5 }' "$LEDGER"/records/*.tsv | sort -u)"

RED=0
number=0
# The configurations come on descriptor 3: a test that reads standard input would otherwise
# swallow the rest of the list.
while IFS=$'\t' read -r package target features <&3; do
    number=$((number + 1))
    select=(-p "$package")
    case "$target" in
        lib) select+=(--lib) ;;
        bin:*) select+=(--bin "${target#bin:}") ;;
        test:*) select+=(--test "${target#test:}") ;;
        example:*) select+=(--example "${target#example:}") ;;
        *) echo "unknown target: $target" >&2; RED=1; continue ;;
    esac
    case "$features" in
        default) ;;
        none) select+=(--no-default-features) ;;
        default,*) select+=(--features "${features#default,}") ;;
        *) select+=(--no-default-features --features "$features") ;;
    esac
    header=("# package=$package" "# target=$target" "# features=$features")
    name="$RUNS/$number"
    log="$LOGS/$number.log"
    echo "== $number: $package $target $features"
    # The window harness has its own main: no listing, and its report is its output.
    if [ "$package $target" = "pleochroma-worker test:gui_screens" ]; then
        {
            printf '%s\n' "${header[@]}" "# kind=run" "# flags=uiprobe"
            SLINT_EMIT_DEBUG_INFO=1 "${CARGO[@]}" test "${select[@]}" 2> "$log"
        } > "$name-run.txt" || RED=1
    else
        {
            printf '%s\n' "${header[@]}" "# kind=list"
            "${CARGO[@]}" test "${select[@]}" -- --list 2> "$log"
        } > "$name-list.txt" || RED=1
        {
            printf '%s\n' "${header[@]}" "# kind=run" "# flags=--show-output"
            "${CARGO[@]}" test "${select[@]}" --no-fail-fast -- --show-output 2>> "$log"
        } > "$name-run.txt" || RED=1
    fi
    if [ "$COVERAGE" -eq 1 ]; then
        lcov="$LOGS/$number.lcov"
        # Test files stay in the report: the assertions are what is looked up.
        SLINT_EMIT_DEBUG_INFO=1 "${CARGO[@]}" llvm-cov "${select[@]}" --lcov --output-path "$lcov" \
            --disable-default-ignore-filename-regex \
            --ignore-filename-regex '(^|/)(vendor|target)/|/\.cargo/|/rustc/' >> "$log" 2>&1 || RED=1
        if [ -f "$lcov" ]; then
            "${CARGO[@]}" run -q -p pleochroma-rules --example reached_rows -- \
                "$LEDGER" "$package" "$target" "$features" "$lcov" \
                >> "$LOGS/coverage-rows.tsv" 2>> "$LOGS/missing.log" || RED=1
        fi
    fi
done 3<<< "$CONFIGS"

# The old coverage rows go even when no new one was made: they belong to older sources.
if [ "$COVERAGE" -eq 1 ]; then
    touch "$LOGS/coverage-rows.tsv"
    {
        [ ! -f "$LEDGER/reached.tsv" ] || awk -F'\t' '$6 != "coverage"' "$LEDGER/reached.tsv"
        cat "$LOGS/coverage-rows.tsv"
    } > "$LOGS/reached.tsv"
    cp "$LOGS/reached.tsv" "$LEDGER/reached.tsv"
fi

echo "$number configurations; run files in $RUNS, cargo output in $LOGS"
exit "$RED"
