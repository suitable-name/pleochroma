#!/usr/bin/env python3
"""Helper of scripts/run_all_checks.sh and scripts/run_tests_on_request.sh (never needed by hand).

Subcommands (run from the repository root; each prints one result on stdout):

  features
      The cargo `--features` value of the test build both scripts share: every feature of every
      workspace member, except the features in EXCLUDED_FEATURES and any feature that turns one of
      them on (directly or through another feature of the same package). One build therefore
      tests every optional code path but the retired beam tracer and the UI-harness targets (the
      UI harness and the tutorial videos run on their own).

  off-filters DIR FEATURE...
      The test-name filters of the tests under DIR that exist only while one of the FEATUREs is off
      (`#[cfg(not(feature = "F"))]` on a test, or on a test module), one per line. The test build
      above has every feature on, so these tests run in a reduced build of their own.

  not-checks
      The names of the ignored tests that are tools, not checks (their #[ignore] reason names a
      manual probe, a diagnostic, a writer, the network, a corpus, special hardware or a release
      build), one per line. The long-test script runs every other ignored test.
"""

import json
import os
import re
import subprocess
import sys

EXCLUDED_FEATURES = {"beam", "ui-harness", "render-bench"}

# Ignore reasons of tests that are not checks to run on every long round.
NOT_A_CHECK = re.compile(
    r"manual|requires|needs (the hdr|working multicast|a fixture)|reads |writes |prints|"
    r"hits the live|opens the real|diagnostic|PNG gallery|measures |timing|pinned at Gate A|"
    r"stall reproduction|--release|beam|CUDA|Windows math library",
    re.IGNORECASE,
)
# The reason of `#[ignore = "..."]` and of `#[cfg_attr(<cfg>, ignore = "...")]`. The string may run
# over several lines (a backslash at the end of a line continues it).
IGNORE_ATTR = re.compile(r'(?:#\[\s*|,\s*)ignore\s*=\s*"((?:[^"\\]|\\.)*)"', re.DOTALL)
FN_NAME = re.compile(r"\bfn\s+(\w+)")
OFF_ATTR = re.compile(r'#\[cfg\((?:all\(\s*test\s*,\s*)?not\(feature\s*=\s*"([^"]+)"\)')
TEST_ITEM = re.compile(r"#\[test\]|\bmod\s+(\w+)|\bfn\s+(\w+)")


def rust_files(root):
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [d for d in dirnames if d not in ("target", ".git", "owner-run-logs", "tut_debug", "vendor")]
        for name in filenames:
            if name.endswith(".rs"):
                yield os.path.join(dirpath, name)


def features():
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"], text=True))
    members = set(meta["workspace_members"])
    out = []
    for pkg in meta["packages"]:
        if pkg["id"] not in members:
            continue
        table = pkg["features"]
        bad = set(EXCLUDED_FEATURES)
        changed = True
        while changed:  # a feature that turns on an excluded one is excluded too
            changed = False
            for feat, enables in table.items():
                if feat in bad:
                    continue
                for item in enables:
                    if "/" in item:  # "pkg/feat" or "pkg?/feat": another package's feature
                        hit = item.split("/", 1)[1] in EXCLUDED_FEATURES
                    else:  # "feat" of this package ("dep:x" never matches)
                        hit = item in bad
                    if hit:
                        bad.add(feat)
                        changed = True
                        break
        for feat in sorted(table):
            if feat != "default" and feat not in bad:
                out.append(f"{pkg['name']}/{feat}")
    print(",".join(out))


def off_filters(directory, wanted):
    names = []
    for path in rust_files(directory):
        lines = open(path, encoding="utf-8", errors="replace").read().split("\n")
        for i, line in enumerate(lines):
            m = OFF_ATTR.search(line)
            if not m or m.group(1) not in wanted:
                continue
            following = lines[i + 1:i + 5]
            is_test = any("#[test]" in l for l in following) or "test" in os.path.basename(path) \
                or os.sep + "tests" + os.sep in path
            for l in following:
                t = TEST_ITEM.search(l)
                if t and (t.group(1) or t.group(2)):
                    name = t.group(1) or t.group(2)
                    if is_test or (t.group(1) and "test" in name):
                        names.append(name)
                    break
    for name in sorted(set(names)):
        print(name)


def not_checks():
    names = set()
    for path in rust_files("."):
        text = open(path, encoding="utf-8", errors="replace").read()
        for m in IGNORE_ATTR.finditer(text):
            line_start = text.rfind("\n", 0, m.start()) + 1
            if text[line_start:m.start()].lstrip().startswith("//"):
                continue
            if not NOT_A_CHECK.search(m.group(1)):
                continue
            # The test function is the next `fn`, at most a dozen lines below the attribute.
            f = FN_NAME.search(text, m.end())
            if f and text.count("\n", m.end(), f.start()) < 12:
                names.add(f.group(1))
    for name in sorted(names):
        print(name)


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    cmd = sys.argv[1]
    if cmd == "features":
        features()
    elif cmd == "off-filters" and len(sys.argv) >= 4:
        off_filters(sys.argv[2], set(sys.argv[3:]))
    elif cmd == "not-checks":
        not_checks()
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
