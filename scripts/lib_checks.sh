# Sourced by scripts/run_all_checks.sh, scripts/run_tests_on_request.sh and scripts/run_pins.sh
# (never run on its own): their shared setup, step runner and summary. The log folder holds
# summary.md, failed.txt (the failing tests by name) and skipped.txt (the tests that reported a
# skip).
#
#   . "$REPO/scripts/lib_checks.sh"
#   checks_setup NAME          # after the options: cd, fresh sources, GPU workaround, log folder,
#                              # MAIN_FEATURES (the shared test build's features) and BUILD_ARGS
#                              # (its cargo selection, without the target flags)
#   step NAME COMMAND...       # runs one step: a summary row with its exit code and minutes
#   clippy_step NAME COMMAND...  # a step whose row also counts the warnings (clippy exits 0 on them)
#   test_step NAME COMMAND...  # a step whose row also counts passed / failed / ignored tests
#   skip_step NAME REASON      # a step that cannot run on this machine (listed, not red)
#   check_runner PLAN          # RUNNER_ENV, the `env` assignment that makes cargo start every
#                              # test binary through scripts/check_tool.py (PLAN `-`: list)
#   checks_finish              # prints the summary and exits 1 when a row is red
#
# The caller sets REPO, RADV (on/off), TIMEOUT (hard stop per step, `timeout` syntax) and STALL
# (seconds without a new log line before a step counts as stalled and is killed).

checks_setup() {
    local name="$1"
    cd "$REPO" || { echo "no repo at $REPO" >&2; exit 2; }
    # Sources that differ from the last run's get the current time, so cargo rebuilds what changed
    # even when the copied files keep older times (scripts/fresh_sources.sh).
    . "$REPO/scripts/fresh_sources.sh"
    fresh_sources
    export RUST_MIN_STACK="${RUST_MIN_STACK:-16777216}"
    # The GPU tests run with the driver workaround the app runs with (scripts/radv_workaround.sh).
    . "$REPO/scripts/radv_workaround.sh"
    radv_test_workaround "$RADV" "$REPO"
    MAIN_FEATURES=$(python3 "$REPO/scripts/check_tool.py" features) || {
        echo "scripts/check_tool.py features failed (needs python3 and cargo metadata)" >&2
        exit 2
    }
    # A test may skip for want of a program only where it is not installed: python3 has just run.
    export PLEOCHROMA_REQUIRE_PYTHON=1
    if pwsh -NoProfile -Command 'exit 0' > /dev/null 2>&1; then export PLEOCHROMA_REQUIRE_PWSH=1; fi
    # The cargo selection of run_tests_on_request.sh and run_pins.sh, so they share one build.
    BUILD_ARGS=(--workspace --features "$MAIN_FEATURES" --profile quick-release)
    OUT_DIR="$REPO/owner-run-logs/$name-$(date +%Y-%m-%d_%H%M%S)"
    mkdir -p "$OUT_DIR"
    SUMMARY="$OUT_DIR/summary.md"
    RED=0
    CURRENT_PID=""
    trap 'checks_interrupted' INT TERM HUP
    {
        echo "# $name, $(date '+%Y-%m-%d %H:%M')"
        echo
        # The code that ran: "-dirty" says the tree differs from HEAD; "sources" is sources_hash
        # (fresh_sources.sh), the same on any machine for the same files.
        echo "Repo: $REPO (git: $(git describe --always --dirty 2>/dev/null || echo unknown), version: $(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1), sources: $(sources_hash))"
        echo "Toolchain: $(rustc -V 2>/dev/null || echo unknown), $(cargo -V 2>/dev/null || echo unknown)"
        echo "GPU driver: $RADV_STATUS"
        echo "Test build features: $MAIN_FEATURES"
        echo
        echo "| step | exit | minutes | result |"
        echo "| --- | --- | --- | --- |"
    } > "$SUMMARY"
}

# Ctrl-C, TERM or a closed terminal: stop the running step and list the round as interrupted.
checks_interrupted() {
    if [ -n "$CURRENT_PID" ]; then
        kill -KILL -- "-$CURRENT_PID" 2>/dev/null
    fi
    echo "| (interrupted) | - | - | the round was stopped |" >> "$SUMMARY"
    echo
    cat "$SUMMARY"
    exit 130
}

# run_logged NAME COMMAND...: runs COMMAND in a process group of its own with the hard stop and the
# stall detector, shows its output and writes it to NAME.log. Sets STEP_STATUS, STEP_NOTE and
# STEP_MINUTES.
run_logged() {
    local name="$1"; shift
    local log="$OUT_DIR/$name.log"
    echo
    echo "== $name: $*"
    echo "\$ $*" > "$log"
    local start=$SECONDS
    STEP_NOTE=""
    setsid timeout --kill-after=30s "$TIMEOUT" "$@" >> "$log" 2>&1 &
    CURRENT_PID=$!
    tail -n +2 -f --pid="$CURRENT_PID" "$log" &
    local tail_pid=$!
    while kill -0 "$CURRENT_PID" 2>/dev/null; do
        sleep 5
        local quiet=$(( $(date +%s) - $(stat -c %Y "$log" 2>/dev/null || date +%s) ))
        if [ "$quiet" -ge "$STALL" ]; then
            STEP_NOTE="stalled: no output for $quiet s, killed"
            echo "== $name: $STEP_NOTE" | tee -a "$log"
            kill -KILL -- "-$CURRENT_PID" 2>/dev/null
            break
        fi
    done
    wait "$CURRENT_PID" 2>/dev/null
    STEP_STATUS=$?
    CURRENT_PID=""
    wait "$tail_pid" 2>/dev/null
    if [ -z "$STEP_NOTE" ] && { [ "$STEP_STATUS" -eq 124 ] || [ "$STEP_STATUS" -eq 137 ]; }; then
        STEP_NOTE="hard stop $TIMEOUT"
    fi
    # Tenths of a minute, so that a step of a few seconds is not shown as zero.
    STEP_MINUTES=$(awk -v s="$(( SECONDS - start ))" 'BEGIN { printf "%.1f", s / 60 }')
}

# row NAME RESULT: the summary row of the step that just ran; a non-zero exit makes the round red.
row() {
    local result="$2"
    if [ -n "$STEP_NOTE" ]; then result="$STEP_NOTE${result:+; $result}"; fi
    [ "$STEP_STATUS" -eq 0 ] || RED=1
    echo "| $1 | $STEP_STATUS | $STEP_MINUTES | $result |" >> "$SUMMARY"
}

step() {
    local name="$1"; shift
    run_logged "$name" "$@"
    row "$name" ""
}

# The warnings of a cargo log: every line that starts one, without cargo's per-crate totals, its
# "build failed" line and two notes that are no warnings of the code: that the vendored Android
# patch is unused in a non-Android build (`[patch.crates-io]`), and the line of the build script
# of Slint's Android backend that ANDROID_BUILD_TOOLS_VERSION is not set and which version it
# takes (it is about the machine's environment; the owner left it out on 2026-12-01). Clippy
# exits 0 on warnings (the workspace lints are `warn`).
warning_count() {
    grep -E '^warning|: warning:' "$1" \
        | grep -cvE '^warning: (`[^`]+` \(.+\) generated [0-9]+ warnings?|build failed|patch `[^`]+` was not used in the crate graph|i-slint-backend-android-activity@[^ ]+ ANDROID_BUILD_TOOLS_VERSION environment variable is not set)'
}

clippy_step() {
    local name="$1"; shift
    run_logged "$name" "$@"
    local count
    count=$(warning_count "$OUT_DIR/$name.log")
    [ "$count" -eq 0 ] || RED=1
    row "$name" "$count warning(s)"
}

# test_step: also sums cargo's "test result:" lines; a step that ran no test at all (a filter that
# matches nothing exits 0) is red, and the build's own warnings are counted.
test_step() {
    local name="$1"; shift
    run_logged "$name" "$@"
    local log="$OUT_DIR/$name.log" passed failed ignored count
    passed=$(sed -n 's/^test result: .* \([0-9][0-9]*\) passed;.*/\1/p' "$log" | awk '{ n += $1 } END { print n + 0 }')
    failed=$(sed -n 's/^test result: .* \([0-9][0-9]*\) failed;.*/\1/p' "$log" | awk '{ n += $1 } END { print n + 0 }')
    ignored=$(sed -n 's/^test result: .* \([0-9][0-9]*\) ignored;.*/\1/p' "$log" | awk '{ n += $1 } END { print n + 0 }')
    count=$(warning_count "$log")
    local result="$passed passed, $failed failed, $ignored ignored, $count build warning(s)"
    if [ "$STEP_STATUS" -eq 0 ] && [ "$passed" -eq 0 ]; then
        result="NO TESTS RAN (does the filter match?); $result"
        RED=1
    fi
    [ "$count" -eq 0 ] || RED=1
    # The tests that reported a skip; they do not make the round red.
    local skipped
    skipped=$(python3 "$REPO/scripts/check_tool.py" skips "$log")
    if [ -n "$skipped" ]; then
        printf '%s\n' "$skipped" | sed "s|^|$name: |" >> "$OUT_DIR/skipped.txt"
        result="$result, $(printf '%s\n' "$skipped" | wc -l) skipped"
    fi
    row "$name" "$result"
    # The failing tests by name, for a quick look without opening the log.
    grep -E '^test .* \.\.\. FAILED$' "$log" | sed 's/^test \(.*\) \.\.\. FAILED$/    FAILED: \1/' \
        >> "$OUT_DIR/failed.txt"
}

# The runner path and the plan must hold from every package folder, and cargo splits the value at
# white space.
check_runner() {
    local plan="$1" script="$PWD/scripts/check_tool.py" host
    [[ "$plan" == - || "$plan" == /* ]] || plan="$PWD/$plan"
    if [[ "$script$plan" =~ [[:space:]] ]]; then
        echo "the repository path must hold no white space: $PWD" >&2
        exit 2
    fi
    host=$(rustc -vV | sed -n 's/^host: //p' | tr 'a-z-' 'A-Z_')
    RUNNER_ENV="CARGO_TARGET_${host}_RUNNER=python3 $script runner $plan"
}

skip_step() {
    echo
    echo "== $1: skipped ($2)"
    echo "| $1 | - | 0 | skipped: $2 |" >> "$SUMMARY"
}

checks_finish() {
    echo
    cat "$SUMMARY"
    if [ -s "$OUT_DIR/failed.txt" ]; then
        echo
        echo "Failed tests:"
        cat "$OUT_DIR/failed.txt"
    fi
    if [ -s "$OUT_DIR/skipped.txt" ]; then
        echo
        echo "Skipped tests:"
        cat "$OUT_DIR/skipped.txt"
    fi
    echo
    echo "Logs: $OUT_DIR"
    if [ "$RED" -ne 0 ]; then
        echo "Result: RED (a step failed, warned, stalled or ran no test)"
        exit 1
    fi
    echo "Result: green"
    exit 0
}
