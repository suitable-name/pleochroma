#!/usr/bin/env bash
# The whole check round of the workspace on the Linux GPU machine: every clippy configuration and
# every test, each exactly once. The tests that take over a minute (ignored in source) run with
# scripts/run_tests_on_request.sh, which reuses this round's test build (run it after this one).
#
# Usage (from the repository root, or with --repo):
#   bash scripts/run_all_checks.sh [--repo DIR] [--parts LIST] [--timeout DURATION]
#                                  [--stall SECONDS] [--stock-driver]
#
#   --repo DIR          repository root (default: the current directory)
#   --parts LIST        comma list of the parts to run (default: clippy,test,feature-off,ui)
#   --timeout DURATION  hard stop per step (default 3h; `timeout` syntax)
#   --stall SECONDS     a step whose log gets no new line for this long is killed (default 1800:
#                       cargo prints nothing while it compiles one large crate)
#   --stock-driver      the GPU tests use Mesa's stock shader compiler instead of the RADV
#                       scheduler workaround the app applies (scripts/radv_workaround.sh)
#
# Parts and steps, in this order. Every step runs even when an earlier one failed.
#   clippy        lints only; no test runs. Clippy exits 0 on warnings, so each row counts them.
#     clippy-default    the whole workspace, default features, every target
#     clippy-all        the whole workspace but the Android app, every feature, every target: the
#                       only step that compiles the retired beam tracer
#     clippy-ui-all     the four UI test targets of pleochroma-cut (ui_harness, ui_static,
#                       ui_screens, tutorial_videos) with every feature. They are `test = false`,
#                       which keeps them out of "every target" above, so they are named here; the
#                       libraries are the ones clippy-all has just checked
#     clippy-ui         the same four targets with `ui-harness` alone, which is the build the ui
#                       part runs: the code for a feature that is off, and what is unused
#                       without the other features
#     clippy-web-gpu    pleochroma with exactly the web GPU app's features (gpu,hdr)
#     clippy-worker     pleochroma-worker with `worker` alone (no gui, gpu or beam)
#     clippy-wasm       the browser apps for wasm32, and the browser app's unit tests, which
#                       compile only for wasm32 (there is no wasm test runner, so this is their check)
#     clippy-android    the Android app for arm64-v8a (cargo ndk); skipped without cargo-ndk. The
#                       build script of Slint's Android backend prints a "warning" that
#                       ANDROID_BUILD_TOOLS_VERSION is not set; that line is not counted
#                       (scripts/lib_checks.sh, warning_count)
#   test          ONE test build: every feature of every member except beam, ui-harness and
#                 render-bench (scripts/check_tool.py features), the lib, bin and test targets.
#     test              every test; its row also counts the build's rustc warnings (adaptive
#                       sampling without beam, and the Android desktop preview, compile only here).
#                       Beam is off in this build, so the beam-off tests run here too.
#     doc               the doctests, with the same features (no library is compiled again)
#   feature-off   the tests that exist only while a feature is ON in the test build but OFF here
#                 (`#[cfg(not(feature = ...))]`, found by scripts/check_tool.py off-filters): each
#                 small build runs only those tests.
#     off-adaptive      pleochroma-cut, -cli and -worker in their default builds (adaptive off)
#     off-worker        pleochroma-worker with no feature (no gui, gpu or worker)
#     off-compression   pleochroma-net without compression
#   ui            the UI harness (`cargo ui-harness`: the `harness` profile, about 1-1.5 h).
#                 The tutorial videos are not part of this round.
#
# Output: <repo>/owner-run-logs/all-checks-<timestamp>/ with one log per step, summary.md and
# failed.txt (the failing tests by name). The script exits 1 when a step failed, warned, stalled or
# ran no test.

set -u

REPO="$(pwd)"
PARTS="clippy,test,feature-off,ui"
TIMEOUT=3h
STALL=1800
RADV=on
while [ $# -gt 0 ]; do
    case "$1" in
        --repo) REPO="$2"; shift 2 ;;
        --parts) PARTS="$2"; shift 2 ;;
        --timeout) TIMEOUT="$2"; shift 2 ;;
        --stall) STALL="$2"; shift 2 ;;
        --stock-driver) RADV=off; shift ;;
        -h|--help) sed -n '2,/^$/p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
done

. "$REPO/scripts/lib_checks.sh"
checks_setup all-checks

wants() { [[ ",$PARTS," == *",$1,"* ]]; }
# The test-name filters of the tests under DIR that exist only while one of FEATURE... is off.
off_filters() { python3 "$REPO/scripts/check_tool.py" off-filters "$@"; }

if wants clippy; then
    clippy_step clippy-default cargo clippy --workspace --all-targets
    clippy_step clippy-all cargo clippy --workspace --exclude pleochroma-mobile-android \
        --all-targets --all-features
    # The UI test targets of pleochroma-cut are `test = false` (they run only on command), and
    # --all-targets selects only the targets `cargo test` would run, so the two steps above do
    # not compile them. Named, they are linted twice: with every feature, on the libraries
    # clippy-all has just checked, and with ui-harness alone, the build of the ui part.
    ui_tests=(--test ui_harness --test ui_static --test ui_screens --test tutorial_videos)
    clippy_step clippy-ui-all cargo clippy --workspace --exclude pleochroma-mobile-android \
        --all-features "${ui_tests[@]}"
    clippy_step clippy-ui cargo clippy -p pleochroma-cut --features ui-harness "${ui_tests[@]}"
    clippy_step clippy-web-gpu cargo clippy -p pleochroma --features gpu,hdr --all-targets
    clippy_step clippy-worker cargo clippy -p pleochroma-worker --no-default-features \
        --features worker --all-targets
    sysroot=$(rustc --print sysroot 2>/dev/null || true)
    if [ -d "$sysroot/lib/rustlib/wasm32-unknown-unknown/lib" ]; then
        clippy_step clippy-wasm cargo clippy -p pleochroma-web -p pleochroma-web-gpu \
            -p pleochroma-web-compute --target wasm32-unknown-unknown
        clippy_step clippy-wasm-tests cargo clippy -p pleochroma-web \
            --target wasm32-unknown-unknown --tests
    else
        skip_step clippy-wasm "no wasm32-unknown-unknown standard library (rustup target add wasm32-unknown-unknown)"
    fi
    if cargo ndk --version > /dev/null 2>&1; then
        clippy_step clippy-android cargo ndk -t arm64-v8a clippy -p pleochroma-mobile-android \
            --all-targets
    else
        skip_step clippy-android "cargo-ndk not installed"
    fi
fi

if wants test; then
    test_step test cargo test --workspace --features "$MAIN_FEATURES" --lib --bins --tests \
        --no-fail-fast
    test_step doc cargo test --workspace --features "$MAIN_FEATURES" --doc --no-fail-fast
fi

if wants feature-off; then
    mapfile -t filters < <(off_filters apps adaptive-sampling)
    test_step off-adaptive cargo test -p pleochroma-cut -p pleochroma-cli -p pleochroma-worker \
        --lib --bins --tests --no-fail-fast -- "${filters[@]}"
    mapfile -t filters < <(off_filters apps/pleochroma-worker gui gpu worker)
    test_step off-worker cargo test -p pleochroma-worker --no-default-features --lib \
        --no-fail-fast -- "${filters[@]}"
    mapfile -t filters < <(off_filters crates/pleochroma-net compression)
    test_step off-compression cargo test -p pleochroma-net --no-default-features --lib \
        --no-fail-fast -- "${filters[@]}"
fi

if wants ui; then
    # The command of the cargo alias `ui-harness` (.cargo/config.toml, which a clone lacks). An
    # earlier run's report must not pass for this run's; uiprobe's verdict line (PASS, FAIL or
    # ABORT) goes into the row, and the report is kept with the logs.
    reports="${CARGO_TARGET_DIR:-$REPO/target}/ui-harness"
    rm -f "$reports/report.md" "$reports/report.json"
    run_logged ui-harness cargo test -p pleochroma-cut --features ui-harness --profile harness \
        --test ui_harness
    cp -f "$reports/report.md" "$reports/report.json" "$OUT_DIR/" 2>/dev/null
    verdict=$(grep -E '^uiprobe: (PASS|FAIL|ABORT)' "$OUT_DIR/ui-harness.log" | tail -n 1)
    [[ "$verdict" == "uiprobe: PASS"* ]] || RED=1
    [ -f "$OUT_DIR/report.md" ] || verdict="${verdict:+$verdict, }no report written"
    row ui-harness "${verdict:-no uiprobe verdict}"
fi

checks_finish
