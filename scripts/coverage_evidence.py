"""What scripts/coverage_tool.py `branch-inventory` checks beside the export (imported by it, not
run by hand): the test logs, the raw profiles and instrumented objects, the rows of an earlier
report and the owners of the gaps."""

import os
import re

RUNNING = re.compile(r"^\s*Running (?:unittests )?(\S+) \(.*?([^/\\ ]+?)-[0-9a-f]{16}(?:\.exe)?\)")
TEST_LINE = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. (.*)$")
RESULT = re.compile(r"^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored")
# llvm-cov and llvm-profdata say this when profiles and binaries do not belong together.
MISMATCH = re.compile(r"mismatched (?:data|hash)|raw profile version mismatch|malformed instrumentation"
                      r"|invalid instrumentation profile|no profile can be merged")
OBJECT = re.compile(r"-[0-9a-f]{16}(?:\.exe)?$")
# Where cargo puts test binaries: `deps/`, or `build/PACKAGE/HASH/out/` in the build-dir layout.
# Build scripts share the latter and are no instrumented object of the run.
OBJECT_FOLDERS = ("deps", "out")
BUILD_SCRIPT = ("build_script_", "build-script-")


def read_logs(paths):
    """The targets, the tests that ran or were ignored, the failed ones, the skip lines, the
    counts of libtest's result lines (progress lines are none) and the profile warnings."""
    targets, tests, failed, ignored, skips, warnings = set(), set(), set(), set(), set(), set()
    counts = {"passed": 0, "failed": 0, "ignored": 0}
    for path in paths:
        target = "?"
        with open(path, encoding="utf-8", errors="replace") as f:
            for line in f:
                line = line.rstrip("\n")
                running, test, result = RUNNING.match(line), TEST_LINE.match(line), RESULT.match(line)
                if running:
                    target = f"{running.group(2)} {running.group(1)}".replace("\\", "/")
                    targets.add(target)
                elif result:
                    for name, value in zip(counts, result.groups()):
                        counts[name] += int(value)
                elif test:
                    name = f"{target} {test.group(1)}"
                    (ignored if test.group(2).startswith("ignored") else tests).add(name)
                    if test.group(2).startswith("FAILED"):
                        failed.add(name)
                if "skipped:" in line or "SKIP" in line:
                    skips.add(line[max(line.find("skipped:"), line.find("SKIP")):])
                if MISMATCH.search(line):
                    warnings.add(line.strip())
    if not tests:
        raise ValueError("the logs show no test that ran: a run of nothing covers nothing")
    return {"targets": sorted(targets), "tests": sorted(tests), "failed": sorted(failed),
            "ignored": sorted(ignored), "skips": sorted(skips), "counts": counts,
            "warnings": sorted(warnings)}


def profile_inventory(folder, sources):
    """The raw profiles and test binaries below `folder` (cargo-llvm-cov's target folder), and
    a warning for each that is older than the newest of `sources`."""
    newest = max(os.path.getmtime(path) for path in sources)
    profiles, objects, warnings = [], [], []
    for directory, _, names in os.walk(folder):
        holds_objects = os.path.basename(directory) in OBJECT_FOLDERS
        for name in sorted(names):
            path = os.path.join(directory, name)
            listed = profiles if name.endswith((".profraw", ".profdata")) else None
            if (listed is None and holds_objects and OBJECT.search(name)
                    and not name.startswith(BUILD_SCRIPT)):
                listed = objects
            if listed is None:
                continue
            listed.append({"path": os.path.relpath(path, folder).replace("\\", "/"),
                           "bytes": os.path.getsize(path)})
            if os.path.getmtime(path) < newest:
                warnings.append(f"stale: {listed[-1]['path']} is older than the sources")
    if not any(p["path"].endswith(".profraw") for p in profiles):
        warnings.append(f"no raw profile below {folder}")
    if not objects:
        warnings.append(f"no instrumented test binary below {folder}")
    return {"profiles": profiles, "objects": objects}, warnings


def figures(entry):
    """llvm-cov's branch outcomes, missed outcomes, functions and uncalled functions."""
    out = []
    for key in ("branches", "functions"):
        value = entry["raw"].get(key)
        out += [value["count"], value["count"] - value["covered"]] if value else [None, None]
    return out


FIGURES = ("branch outcomes", "missed outcomes", "functions", "uncalled functions")


def reconcile_rows(files, folder, rows_path):
    """Holds llvm-cov's file totals against a list of rows, one per line: `FILE` alone, or
    `FILE OUTCOMES MISSED FUNCTIONS UNCALLED [REASON]` with `-` for a figure the earlier report
    did not give, and optionally a `TOTAL` row. Prints the sums over the rows and returns what
    does not reconcile; a figure that changed passes with a reason."""
    with open(rows_path, encoding="utf-8") as f:
        rows = [line.split(None, 5) for line in f if line.strip() and not line.startswith("#")]
    total = next((row for row in rows if row[0] == "TOTAL"), None)
    rows = [row for row in rows if row[0] != "TOTAL"]
    paths = [row[0] if row[0] in files else f"{folder}/{row[0]}" for row in rows]
    missing = [p for p in paths if p not in files or not files[p]["raw"]]
    if missing or len(set(paths)) != len(paths):
        raise ValueError(f"rows without totals or listed twice: {missing or paths}")
    numbered = any(len(row) > 1 for row in rows)
    problems, sums, earlier = [], [0, 0, 0, 0], [0, 0, 0, 0]
    for row, path in zip(rows, paths):
        reason = row[5].strip() if len(row) > 5 else ""
        for index, now in enumerate(figures(files[path])):
            sums[index] += now or 0
            was = row[index + 1] if index + 1 < len(row) else "-"
            if was == "-":
                continue
            earlier[index] += int(was)
            if int(was) != now:
                text = f"{path}: {FIGURES[index]} {was} then, {now} now"
                print(f"drift: {text} ({reason})") if reason else problems.append(f"drift without reason: {text}")
    if total:
        for index, was in enumerate(total[1:5]):
            if was != "-" and int(was) != earlier[index]:
                problems.append(f"the rows give {earlier[index]} {FIGURES[index]}, TOTAL says {was}")
    left = sorted(p for p, e in files.items()
                  if p not in paths and any(figures(e)[i] for i in (0, 2)))
    if numbered:
        problems += [f"file not among the rows: {p}" for p in left]
    print(f"rows: {sums[0] - sums[1]}/{sums[0]} branch outcomes, {sums[3]} of {sums[2]} functions "
          f"uncalled over {len(paths)} files; files with totals not listed: {', '.join(left) or 'none'}")
    return problems


def read_owners(path):
    """`PATH STEP` lines; a path is a file or a folder ending in `/`, below the source folder."""
    with open(path, encoding="utf-8") as f:
        return [line.split(None, 1) for line in f if line.strip() and not line.startswith("#")]


def owner_of(owners, folder, path):
    relative = path[len(folder) + 1:]
    fits = [(len(prefix), step.strip()) for prefix, step in owners
            if relative == prefix or prefix.endswith("/") and relative.startswith(prefix)]
    return max(fits)[1] if fits else None


def gaps_of(entry):
    """The missed production outcomes and the production functions not shown to run."""
    if entry["test_file"]:
        return 0, 0
    missed = sum(not c[side] for c in entry["conditions"] if not c["test"] for side in ("true", "false"))
    idle = sum(not f["test"] and f["executed"] is not True for f in entry["functions"])
    return missed, idle + sum(not c["executed"] for c in entry["closures"])


def assign_gaps(files, folder, owners_path):
    """Each file with a gap and the step that owns it; a gap nobody owns is a problem."""
    owners = read_owners(owners_path)
    rows, problems = [], []
    for path, entry in files.items():
        missed, idle = gaps_of(entry)
        if not missed and not idle and entry["detail"] != "unknown":
            continue
        step = owner_of(owners, folder, path)
        rows.append(f"- {step or 'NOBODY'} {path}: {missed} outcomes, {idle} functions, {entry['detail']}")
        if step is None and not entry["test_file"]:
            problems.append(f"gap without an owner: {path}")
    return sorted(rows), problems
