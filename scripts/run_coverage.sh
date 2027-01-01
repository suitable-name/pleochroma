#!/usr/bin/env bash
# The coverage round of the workspace on the Linux box: every test configuration the regular rounds
# run, instrumented with cargo-llvm-cov, merged into ONE report. A single `cargo test --workspace`
# leaves out most of the tests (feature builds, the feature-off tests, the long ignored tests, the UI
# harness), so the parts below run them all with --no-report and the report step merges the profiles.
#
# Usage (from the repository root, or with --repo):
#   bash scripts/run_coverage.sh [--repo DIR] [--parts LIST] [--toolchain NAME] [--branch]
#                                [--keep-profiles] [--threads N] [--only-ignored TEXT]
#                                [--timeout DURATION] [--stall SECONDS] [--stock-driver]
#                                [--baseline FILE] [--update-baseline] [--diff-base REF]
#
#   --repo DIR          repository root (default: the current directory)
#   --parts LIST        comma list of the parts to run (default: clean,base,features,feature-off,
#                       ignored,ui,report). Opt-in parts: doc, gpu-harness
#   --toolchain NAME    run cargo as `cargo +NAME` (default: the default toolchain). --branch and the doc
#                       part need a nightly toolchain
#   --branch            branch coverage (`cargo llvm-cov --branch`, nightly): shows the branches a
#                       line count hides, in the solvers above all. Also writes branches.json, the
#                       detailed export of `scripts/coverage_tool.py branch-inventory`, and
#                       toolchain.txt
#   --keep-profiles     do not run the clean part (adds to the profiles of an earlier run)
#   --threads N         test threads of the ignored tests (default 4: these tests are heavy)
#   --only-ignored TEXT run only the ignored tests whose name contains TEXT
#   --timeout DURATION  hard stop per step (default 6h; `timeout` syntax)
#   --stall SECONDS     a step whose log gets no new line for this long is killed (default 3600:
#                       instrumented builds print nothing while they compile one large crate)
#   --stock-driver      the GPU tests use Mesa's stock shader compiler instead of the RADV
#                       scheduler workaround the app applies (scripts/radv_workaround.sh)
#   --baseline FILE     the per-crate line coverage the ratchet compares with (default:
#                       <repo>/owner-run-logs/coverage-baseline.json). The first run writes it
#   --update-baseline   write this run's per-crate coverage as the new baseline
#   --diff-base REF     also list the lines changed since the git REF that no test covers
#                       (diff-cover, when it is installed)
#
# Environment: LLVM_COV and LLVM_PROFDATA name the llvm-cov and llvm-profdata of a system Rust
# (without rustup's llvm-tools-preview); cargo-llvm-cov reads them itself.
#
# Every step builds with the `coverage` profile of Cargo.toml (based on `quick-release`: opt-level
# 3, no LTO, 256 codegen units, plus line tables and kept symbols) and into
# target/llvm-cov-target/coverage, the folder of cargo-llvm-cov: `report` needs every instrumented
# binary in that one profile folder, so every cargo llvm-cov step and the report pass the same
# --profile coverage. Instrumentation still slows the tests compared with run_all_checks.sh, and
# the folder still takes tens of GB. The ui part may need a larger --stall.
#
# Parts and steps, in this order. Every step runs even when an earlier one failed.
#   clean         cargo llvm-cov clean (the profiles of earlier runs)
#   base          every test with the default features (lib, bins and test targets)
#   features      every test with the shared feature set of the checks (scripts/check_tool.py
#                 features: every feature of every member but ui-harness, render-bench), then
#                 the browser app's page tests (pleochroma-web with ui-harness)
#   doc           (opt-in, nightly) the doctests with the same features
#   feature-off   the tests that exist only while a feature is off, as in run_all_checks.sh:
#                 off-adaptive, off-worker, off-compression, off-gpu
#   ignored       the long ignored tests that are checks, as run_tests_on_request.sh picks them
#                 (selected.txt and left-out.txt in the log folder). One run, no stall retry: for
#                 stalls use run_tests_on_request.sh
#   ui            the UI harness of pleochroma-cut: the only run that counts the Slint callback code
#   gpu-harness   (opt-in) the GPU equivalence harness example (needs a GPU adapter)
#   report        the merged report: summary table, html, lcov, json; then the ranked gap list
#                 (scripts/coverage_tool.py gaps), the WGSL entry point check (wgsl), the ratchet
#                 against the baseline and, with --diff-base, diff-cover
#
# What coverage cannot see: WGSL shaders (wgsl.md lists the entry points no GPU test names), wasm32
# code, the Kotlin side of the Android app and the .slint files.
#
# Output: <repo>/owner-run-logs/coverage-<timestamp>/ with one log per step, summary.md, html/,
# coverage.lcov, summary.json, gaps.md, gaps.json, wgsl.md, selected.txt, left-out.txt, with
# --branch branches.json and toolchain.txt and, with --diff-base, diff-cover.md. The script exits 1 when a step failed, warned, stalled or ran no
# test, or when the ratchet found a crate that lost coverage.

set -u

REPO="$(pwd)"
PARTS="clean,base,features,feature-off,ignored,ui,report"
TOOLCHAIN=""
BRANCH=0
KEEP=0
THREADS=4
ONLY=""
TIMEOUT=6h
STALL=3600
RADV=on
BASELINE=""
UPDATE=0
DIFF_BASE=""
while [ $# -gt 0 ]; do
    case "$1" in
        --repo) REPO="$2"; shift 2 ;;
        --parts) PARTS="$2"; shift 2 ;;
        --toolchain) TOOLCHAIN="$2"; shift 2 ;;
        --branch) BRANCH=1; shift ;;
        --keep-profiles) KEEP=1; shift ;;
        --threads) THREADS="$2"; shift 2 ;;
        --only-ignored) ONLY="$2"; shift 2 ;;
        --timeout) TIMEOUT="$2"; shift 2 ;;
        --stall) STALL="$2"; shift 2 ;;
        --stock-driver) RADV=off; shift ;;
        --baseline) BASELINE="$2"; shift 2 ;;
        --update-baseline) UPDATE=1; shift ;;
        --diff-base) DIFF_BASE="$2"; shift 2 ;;
        -h|--help) sed -n '2,/^$/p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done

CARGO=(cargo)
[ -z "$TOOLCHAIN" ] || CARGO=(cargo "+$TOOLCHAIN")
COV=("${CARGO[@]}" llvm-cov)
PROFILE_ARGS=(--profile coverage)
BRANCH_ARGS=()
[ "$BRANCH" -eq 0 ] || BRANCH_ARGS=(--branch)

if ! "${COV[@]}" --version > /dev/null 2>&1; then
    echo "cargo-llvm-cov is not available (cargo install cargo-llvm-cov; rustup component add llvm-tools-preview)" >&2
    exit 2
fi

. "$REPO/scripts/lib_checks.sh"
checks_setup coverage
[ -n "$BASELINE" ] || BASELINE="$REPO/owner-run-logs/coverage-baseline.json"

wants() { [[ ",$PARTS," == *",$1,"* ]]; }
# The test-name filters of the tests under DIR that exist only while one of FEATURE... is off.
off_filters() { python3 "$REPO/scripts/check_tool.py" off-filters "$@"; }
# Every instrumented run adds its profile to the merge; nothing is reported before `report`.
COVRUN=("${COV[@]}" "${PROFILE_ARGS[@]}" --no-report "${BRANCH_ARGS[@]}")

if wants clean && [ "$KEEP" -eq 0 ]; then
    step cov-clean "${COV[@]}" clean --workspace
fi

if wants base; then
    test_step cov-base "${COVRUN[@]}" --workspace --lib --bins --tests --no-fail-fast
fi

if wants features; then
    test_step cov-features "${COVRUN[@]}" --workspace --features "$MAIN_FEATURES" --lib --bins \
        --tests --no-fail-fast
    # The browser app's page tests (run_all_checks.sh's web-page step).
    test_step cov-web-page "${COVRUN[@]}" -p pleochroma-web --features ui-harness --test page \
        --no-fail-fast
fi

if wants doc; then
    if [[ "$TOOLCHAIN" == *nightly* ]]; then
        test_step cov-doc "${COVRUN[@]}" --workspace --features "$MAIN_FEATURES" --doc --no-fail-fast
    else
        skip_step cov-doc "doctest coverage needs a nightly toolchain (--toolchain nightly)"
    fi
fi

if wants feature-off; then
    mapfile -t filters < <(off_filters apps adaptive-sampling)
    test_step cov-off-adaptive "${COVRUN[@]}" -p pleochroma-cut -p pleochroma-cli -p pleochroma-worker \
        --lib --bins --tests --no-fail-fast -- "${filters[@]}"
    mapfile -t filters < <(off_filters apps/pleochroma-worker gui gpu worker)
    test_step cov-off-worker "${COVRUN[@]}" -p pleochroma-worker --no-default-features --lib \
        --no-fail-fast -- "${filters[@]}"
    mapfile -t filters < <(off_filters crates/pleochroma-net compression)
    test_step cov-off-compression "${COVRUN[@]}" -p pleochroma-net --no-default-features --lib \
        --no-fail-fast -- "${filters[@]}"
    mapfile -t filters < <(off_filters crates/pleochroma gpu)
    [ "${#filters[@]}" -gt 0 ] || filters=(no-gpu-off-test-was-found)
    test_step cov-off-gpu "${COVRUN[@]}" -p pleochroma --no-default-features --lib \
        --no-fail-fast -- "${filters[@]}"
fi

if wants ignored; then
    # The ignored tests of the build by target and full name, minus the tools, exactly as
    # scripts/run_tests_on_request.sh selects them (check_tool.py select).
    IGN_ARGS=(--workspace --features "$MAIN_FEATURES" --lib --bins --tests)
    check_runner -
    step cov-list-ignored env "$RUNNER_ENV" "${COVRUN[@]}" "${IGN_ARGS[@]}" -- --ignored --list
    : > "$OUT_DIR/selected.txt"
    : > "$OUT_DIR/left-out.txt"
    if ! python3 "$REPO/scripts/check_tool.py" select "$OUT_DIR/cov-list-ignored.log" "$OUT_DIR" \
        --only "$ONLY"; then
        RED=1
        echo "| cov-selection | 1 | - | tests that cannot be told to be checks or tools (ambiguous.txt) |" >> "$SUMMARY"
    fi
    mapfile -t TESTS < "$OUT_DIR/selected.txt"
    echo
    echo "== ${#TESTS[@]} long tests selected, $(wc -l < "$OUT_DIR/left-out.txt") ignored tools left out"
    if [ "${#TESTS[@]}" -gt 0 ]; then
        check_runner "$OUT_DIR/plan.json"
        test_step cov-ignored env "$RUNNER_ENV" "${COVRUN[@]}" "${IGN_ARGS[@]}" --no-fail-fast -- \
            --ignored --test-threads "$THREADS"
    else
        skip_step cov-ignored "no ignored test selected"
    fi
fi

if wants ui; then
    # The command of run_all_checks.sh's ui part, instrumented and in the coverage profile. An
    # earlier run's report must not pass for this run's.
    reports="${CARGO_TARGET_DIR:-$REPO/target}/ui-harness"
    rm -f "$reports/report.md" "$reports/report.json"
    run_logged cov-ui-harness "${COVRUN[@]}" -p pleochroma-cut --features ui-harness --test ui_harness
    cp -f "$reports/report.md" "$reports/report.json" "$OUT_DIR/" 2>/dev/null
    verdict=$(grep -E '^uiprobe: (PASS|FAIL|ABORT)' "$OUT_DIR/cov-ui-harness.log" | tail -n 1)
    [[ "$verdict" == "uiprobe: PASS"* ]] || RED=1
    [ -f "$OUT_DIR/report.md" ] || verdict="${verdict:+$verdict, }no report written"
    row cov-ui-harness "${verdict:-no uiprobe verdict}"
fi

if wants gpu-harness; then
    # The qualification command of the harness's doc comment, instrumented. Needs a GPU adapter.
    step cov-gpu-harness "${COV[@]}" "${PROFILE_ARGS[@]}" run --no-report "${BRANCH_ARGS[@]}" \
        -p pleochroma --features gpu,gpu-self-test,stone-shadow --example gpu_equivalence_harness
fi

if wants report; then
    # Not counted: vendored code, build scripts, test, example and bench sources and the harness seams.
    IGNORE=(--ignore-filename-regex '(^|/)(vendor|target|tests|examples|benches)/|/build\.rs$|harness_support|(^|/)[^/]*_tests?\.rs$|/tests\.rs$')
    step cov-report-text "${COV[@]}" report "${PROFILE_ARGS[@]}" "${BRANCH_ARGS[@]}" "${IGNORE[@]}" --summary-only
    step cov-report-html "${COV[@]}" report "${PROFILE_ARGS[@]}" "${BRANCH_ARGS[@]}" "${IGNORE[@]}" --html \
        --output-dir "$OUT_DIR/html"
    step cov-report-lcov "${COV[@]}" report "${PROFILE_ARGS[@]}" "${BRANCH_ARGS[@]}" "${IGNORE[@]}" --lcov \
        --output-path "$OUT_DIR/coverage.lcov"
    step cov-report-json "${COV[@]}" report "${PROFILE_ARGS[@]}" "${BRANCH_ARGS[@]}" "${IGNORE[@]}" --json --summary-only \
        --output-path "$OUT_DIR/summary.json"
    if [ "$BRANCH" -eq 1 ]; then
        # Every branch record, test files included: the inventory separates them by source span.
        step cov-report-branches "${COV[@]}" report "${PROFILE_ARGS[@]}" "${BRANCH_ARGS[@]}" \
            --disable-default-ignore-filename-regex \
            --ignore-filename-regex '(^|/)(vendor|target)/|/\.cargo/|/rustc/' --json \
            --output-path "$OUT_DIR/branches.json"
        { rustc ${TOOLCHAIN:+"+$TOOLCHAIN"} --version --verbose; "${COV[@]}" --version; } \
            > "$OUT_DIR/toolchain.txt" 2>&1
    fi
    step cov-gaps python3 "$REPO/scripts/coverage_tool.py" gaps --lcov "$OUT_DIR/coverage.lcov" \
        --out "$OUT_DIR/gaps.md" --json-out "$OUT_DIR/gaps.json"
    step cov-wgsl python3 "$REPO/scripts/coverage_tool.py" wgsl --out "$OUT_DIR/wgsl.md"
    ratchet_args=(--summary "$OUT_DIR/summary.json" --baseline "$BASELINE")
    [ "$UPDATE" -eq 0 ] || ratchet_args+=(--update)
    step cov-ratchet python3 "$REPO/scripts/coverage_tool.py" ratchet "${ratchet_args[@]}"
    if [ -n "$DIFF_BASE" ]; then
        if command -v diff-cover > /dev/null 2>&1; then
            step cov-diff diff-cover "$OUT_DIR/coverage.lcov" --compare-branch "$DIFF_BASE" \
                --markdown-report "$OUT_DIR/diff-cover.md"
        else
            skip_step cov-diff "diff-cover not installed (pipx install diff-cover)"
        fi
    fi
fi

checks_finish
