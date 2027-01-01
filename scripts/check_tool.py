#!/usr/bin/env python3
"""Helper of scripts/run_all_checks.sh and scripts/run_tests_on_request.sh (never needed by hand).

Subcommands (run from the repository root; each prints one result on stdout):

  features
      The cargo `--features` value of the test build both scripts share: every feature of every
      workspace member, except the features in EXCLUDED_FEATURES and any feature that turns one of
      them on (directly or through another feature of the same package). One build therefore
      tests every optional code path but the UI-harness targets (the UI harness and the tutorial
      videos run on their own).

  off-filters DIR FEATURE...
      The test-name filters of the tests under DIR that exist only while one of the FEATUREs is off
      (`#[cfg(not(feature = "F"))]` on a test, on a test module, or on a
      module whose file holds tests), one per line. The test build above has every feature on, so
      these tests run in a reduced build of their own.

  runner PLAN EXE ARG...
      Set as cargo's target runner: prints a `== check-target` line that names the package folder
      and the test binary, then starts EXE. With PLAN `-` it passes ARG... as they are (a listing).
      With a plan file (written by `select`) it adds `--exact` and the names the plan holds for
      this binary, and does not start a binary the plan has no test for. When the sign-off
      invocation sets PLEOCHROMA_CHECK_FEATURES, its marker includes that selection and a digest
      of the executable. After the binary ends the runner prints its named skip and reached
      records (`== check-skip TEST<TAB>REASON`, `== check-reached TEST`) and their closing count.

  select LIST_LOG OUT_DIR [--only TEXT] [--exclude TEXT]
      Sorts the ignored tests of a `-- --ignored --list` log made with `runner -` into
      OUT_DIR/selected.txt, left-out.txt (tools, not checks: their #[ignore] reason names a manual
      probe, a diagnostic, a writer, the network, a corpus, special hardware or a release build),
      excluded.txt and ambiguous.txt, and writes OUT_DIR/plan.json. A test is told apart by its
      package, its target's root file and its full path, so a tool never takes a check of the
      same name with it. A test whose source cannot be found, whose module file is missing, or
      whose reason cannot be told (a bare `#[ignore]`, a reason that is no string literal) is
      ambiguous, is not run, and makes the command exit 1. A `macro_rules!` test is found through
      the `name =>` rows of its invocation when its pattern is `$name:ident =>`.

  remaining OUT_DIR RUN_LOG
      After a stalled run: takes the finished tests of RUN_LOG and those that were running
      (appended to OUT_DIR/stalled.txt) out of OUT_DIR/plan.json and prints how many are left.

  signoff SPEC LIST_LOG RUN_LOG
      Checks the cases of SPEC (scripts/signoff_cases.txt) against a listing and a run log made
      with `runner -`: each result belongs to the target, feature selection and exact executable
      that listed it. Every case must pass, and a family needs one real pass and a result for
      each listed member. A conditional test needs its own reached or skipped receipt.
      Exits 1 and names each miss.

  pin-signoff SPEC STEP FEATURES LIST_LOG RUN_LOG
      Checks a Linux pin step with the same executable receipts as signoff. Each exact case
      must print a reached receipt after comparing its reference on the compiled pinned target.

  signoff-filters SPEC
      The names of SPEC, one per line, as the test filters of the sign-off run.

  skips RUN_LOG
      The tests that reported a skip in RUN_LOG (`skipped: ...`), one line each.
"""

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile

EXCLUDED_FEATURES = {"ui-harness", "render-bench"}
# The file the tests append their skips to (`pleochroma_vault::test_designs::record_skip`).
SKIP_RECORD_ENV = "PLEOCHROMA_SKIP_RECORD"
REACHED_RECORD_ENV = "PLEOCHROMA_SIGNOFF_REACHED_RECORD"
FEATURES_ENV = "PLEOCHROMA_CHECK_FEATURES"

# Ignore reasons of tests that are not checks to run on every long round.
NOT_A_CHECK = re.compile(
    r"manual|requires|needs (the hdr|working multicast|a fixture)|reads |writes |prints|"
    r"hits the live|opens the real|diagnostic|PNG gallery|measures |timing|pinned at Gate A|"
    r"stall reproduction|--release|CUDA|Windows math library",
    re.IGNORECASE,
)
# The reason of `#[ignore = "..."]` and of `#[cfg_attr(<cfg>, ignore = "...")]`. The string may run
# over several lines (a backslash at the end of a line continues it).
IGNORE_ATTR = re.compile(
    r'(?:#\s*\[\s*|,\s*)ignore\s*=\s*(?:"((?:[^"\\]|\\.)*)"|r(#*)"(.*?)"\2)', re.DOTALL)
# Comments, strings (raw ones too) and character literals; a block comment may nest, so only
# its opening is matched here.
LITERAL_OR_COMMENT = re.compile(
    r'//[^\n]*|(?P<block>/\*)|[bc]?r(?P<hashes>#*)"(?:.|\n)*?"(?P=hashes)'
    r'|[bc]?"(?:\\(?:.|\n)|[^"\\])*"'
    r"|b?'(?:\\.[^\n']*|[^\\\n'])'")
WORD = re.compile(r"\w+")
BLOCK_MARK = re.compile(r"/\*|\*/")
ITEM = re.compile(
    r"(?P<attr>#\s*!?\[)|(?P<macro>\bmacro_rules\s*!\s*(?P<macro_name>\w*))"
    r"|\bmod\s+(?:r#)?(?P<mod>\w+)\s*(?P<tail>[{;])|\bfn\s+(?:r#)?(?P<fn>\$?\w+)"
    r"|\b(?P<call>\w+)\s*!\s*(?=[(\[{])|(?P<brace>[{}])")
# A row of a test macro's invocation, and the pattern of a macro that takes one test per row.
ROW = re.compile(r"(?:r#)?(\w+)\s*=>")
ROW_PATTERN = r"\$%s\s*:\s*ident\s*=>"
RUNNING = re.compile(r"^\s*Running (?:unittests )?(.+?) \(.*\)$")
MARKER = re.compile(r"^== check-target ([^\t]+)\t([^\t]+)(?:\t(\S+)\t([a-f0-9]{64}))?$")
SKIP_ROW = re.compile(r"^== check-skip ([^\t]*)\t(.*)$")
REACHED_ROW = re.compile(r"^== check-reached (\S+)$")
RECEIPTS = re.compile(r"^== check-receipts (\d+)$")
LISTED = re.compile(r"^(.+): test$")
RESULT_PREFIX = r"^test (\S+)(?: - should panic)? \.\.\. "
RESULT = re.compile(RESULT_PREFIX + r"(ok|FAILED|ignored.*)$")
INTERRUPTED_SKIP = re.compile(RESULT_PREFIX + r"skipped: .+$")
SLOW = re.compile(r"^test (\S+) has been running for over \d+ seconds$")
# The runner may have written `test x ... ` before the line of the test.
SKIPPED = re.compile(r"^(?:test \S+(?: - should panic)? \.\.\. )?skipped: (.+)$")
OFF_ATTR = re.compile(r'#\[cfg\((?:all\(\s*test\s*,\s*)?not\(feature\s*=\s*"([^"]+)"\)')
TEST_ITEM = re.compile(r"#\[test\]|\bmod\s+(\w+)|\bfn\s+(\w+)")
PATH_ATTR = re.compile(r'#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]')
MOD_DECLARATION = re.compile(r"\bmod\s+\w+\s*;")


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


def module_file_has_tests(path, name, lines, i):
    """Whether the file of the out-of-line module `name`, declared at lines[i] of `path`, holds a test.

    The file is the one named by a `#[path = "..."]` line next to the declaration, else NAME.rs or
    NAME/mod.rs beside the declaring file, or below the folder of a declaring file that is not mod.rs.
    """
    here = os.path.dirname(path)
    stem = os.path.splitext(os.path.basename(path))[0]
    candidates = []
    for l in lines[max(0, i - 3):i + 5]:
        m = PATH_ATTR.search(l)
        if m:
            candidates.append(os.path.join(here, m.group(1)))
    for base in (here, os.path.join(here, stem)):
        candidates.append(os.path.join(base, name + ".rs"))
        candidates.append(os.path.join(base, name, "mod.rs"))
    for candidate in candidates:
        if os.path.isfile(candidate):
            text = open(candidate, encoding="utf-8", errors="replace").read()
            return "#[test]" in text
    return False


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
                    elif t.group(1) and MOD_DECLARATION.search(l) \
                            and module_file_has_tests(path, name, lines, i):
                        names.append(name + "::")
                    break
    for name in sorted(set(names)):
        print(name)


def blank(text):
    """TEXT with the content of comments and literals replaced by spaces; offsets are kept."""
    out = list(text)
    i = 0
    while i < len(text):
        m = LITERAL_OR_COMMENT.match(text, i)
        if not m:
            # An identifier as a whole, so that its last letter never starts a raw string.
            word = WORD.match(text, i)
            i = word.end() if word else i + 1
            continue
        end = m.end()
        if m.group("block"):
            end = block_comment_end(text, i)
        for at in range(i, end):
            if text[at] != "\n":
                out[at] = " "
        i = end
    return "".join(out)


def block_comment_end(text, start):
    depth = 0
    for m in BLOCK_MARK.finditer(text, start):
        depth += 1 if m.group() == "/*" else -1
        if depth == 0:
            return m.end()
    return len(text)


def closing_bracket(code, start):
    """The offset behind the bracket that closes the one at `start`."""
    close = {"[": "]", "(": ")", "{": "}"}[code[start]]
    depth = 0
    for at in range(start, len(code)):
        if code[at] == code[start]:
            depth += 1
        elif code[at] == close:
            depth -= 1
            if depth == 0:
                return at + 1
    return len(code)


def ignore_reason(code_attr, text_attr):
    """The reason of an attribute that ignores a test ("" when none can be read), else None."""
    if not re.search(r"\bignore\b", code_attr):
        return None
    m = IGNORE_ATTR.search(text_attr)
    return (m.group(1) if m.group(1) is not None else m.group(3)) if m else ""


def child_file(path, is_root, stack, name, explicit):
    """The file of `mod name;` declared in `path` inside the inline module folders `stack`,
    or None when there is no such file."""
    here = os.path.dirname(path)
    stem = os.path.splitext(os.path.basename(path))[0]
    base = here if is_root or stem == "mod" else os.path.join(here, stem)
    base = os.path.join(base, *stack)
    if explicit is not None:
        candidates = [os.path.join(base if stack else here, explicit)]
    else:
        candidates = [os.path.join(base, name + ".rs"), os.path.join(base, name, "mod.rs")]
    found = [candidate for candidate in candidates if os.path.isfile(candidate)]
    return found[0] if len(found) == 1 else None


def invocation_rows(code, start):
    """The names of the `name =>` rows directly inside the macro invocation opened at `start`."""
    inner = code[start + 1:closing_bracket(code, start) - 1]
    top, depth = [], 0
    for char in inner:
        if char in "([{":
            depth += 1
        elif char in ")]}":
            depth -= 1
        top.append(char if depth == 0 else " ")
    return ROW.findall("".join(top))


def scan_module(path, is_root, prefix, scan):
    """Maps ignored tests to their full paths, and records missing or ambiguous module files."""
    with open(path, encoding="utf-8", errors="replace") as handle:
        text = handle.read()
    code = blank(text)
    # The inline modules around the position: (name, brace depth, folder of their children).
    stack, depth, pending, explicit = [], 0, None, None
    uncertain_path = False
    macro_next, macro_depth, macro_start = None, None, 0
    templates = {}
    at = 0
    while True:
        m = ITEM.search(code, at)
        if not m:
            return
        at = m.end()
        names = prefix + [name for name, _, _ in stack]
        if m.group("attr"):
            at = closing_bracket(code, m.end() - 1)
            span, attr = text[m.start():at], code[m.start():at]
            reason = ignore_reason(attr, span)
            pending = reason if reason is not None else pending
            named = PATH_ATTR.fullmatch(span)
            if named:
                uncertain_path |= explicit is not None
                explicit = named.group(1)
            elif re.search(r"(?:#\s*\[\s*|,\s*)path\s*=", attr):
                uncertain_path = True
        elif m.group("macro"):
            macro_next, macro_start = m.group("macro_name"), m.start()
        elif m.group("call"):
            if macro_depth is None and m.group("call") in templates:
                for row in invocation_rows(code, m.end()):
                    path_name = "::".join(names + [row])
                    scan["found"].setdefault(path_name, set()).update(templates[m.group("call")])
        elif m.group("mod"):
            module = m.group("mod")
            if uncertain_path:
                scan["unresolved"].add("::".join(names + [module]))
            if m.group("tail") == "{":
                depth += 1
                stack.append((module, depth, explicit or module))
            elif not uncertain_path:
                folders = [folder for _, _, folder in stack]
                child = child_file(path, is_root, folders, module, explicit)
                if child:
                    scan_module(child, explicit is not None, names + [module], scan)
                else:
                    scan["unresolved"].add("::".join(names + [module]))
            explicit, uncertain_path = None, False
        elif m.group("fn"):
            if pending is not None:
                function = m.group("fn")
                if macro_depth is None and not function.startswith("$"):
                    scan["found"].setdefault("::".join(names + [function]), set()).add(pending)
                elif macro_depth is not None and function.startswith("$") and re.search(
                        ROW_PATTERN % function[1:], code[macro_start:m.start()]):
                    templates.setdefault(macro_depth[1], set()).add(pending)
            pending = None
        elif m.group("brace") == "{":
            depth += 1
            if macro_next is not None:
                macro_next, macro_depth = None, (depth, macro_next)
        elif m.group("brace") == "}":
            if stack and stack[-1][1] == depth:
                stack.pop()
            if macro_depth is not None and macro_depth[0] == depth:
                macro_depth = None
            depth -= 1


def is_tool(reason):
    return bool(NOT_A_CHECK.search(reason))


def listed_targets(log):
    """Read each target's identity, executable, source, feature label, digest and output."""
    targets, source = [], None
    with open(log, encoding="utf-8", errors="replace") as handle:
        for line in handle.read().splitlines():
            running = RUNNING.match(line)
            marker = MARKER.match(line)
            if running:
                source = running.group(1)
            elif marker:
                folder, exe, features, digest = marker.groups()
                if source is None:
                    sys.exit(f"{log}: no `Running` line before the target {exe}")
                package = os.path.relpath(folder).replace(os.sep, "/")
                identity = f"{package}:{source.replace(os.sep, '/')}"
                targets.append((identity, exe, os.path.join(folder, source), features, digest, []))
                source = None
            elif targets:
                targets[-1][-1].append(line)
    return targets


def listed_names(lines):
    return [m.group(1) for m in map(LISTED.match, lines) if m]


def classify(targets):
    """The listed tests as (identity, exe, name, kind): "check", "tool" or "ambiguous"."""
    for identity, exe, root, _, _, lines in targets:
        scan = {"found": {}, "unresolved": set()}
        if os.path.isfile(root):
            scan_module(root, True, [], scan)
        for name in listed_names(lines):
            yield identity, exe, name, kind_of(name, scan)


def kind_of(name, scan):
    """"check", "tool" or "ambiguous" for the listed test `name` of a scanned target."""
    reasons = scan["found"].get(name)
    if not reasons or "" in reasons or any(
            name.startswith(module + "::") for module in scan["unresolved"]):
        return "ambiguous"
    kinds = {"tool" if is_tool(reason) else "check" for reason in reasons}
    return kinds.pop() if len(kinds) == 1 else "ambiguous"


def write_lines(folder, name, lines):
    with open(os.path.join(folder, name), "w", encoding="utf-8", newline="\n") as handle:
        handle.writelines(line + "\n" for line in lines)


def select(log, out_dir, only, exclude):
    tests = sorted(classify(listed_targets(log)), key=lambda t: (t[2], t[0]))
    counts = {}
    for _, _, name, _ in tests:
        counts[name] = counts.get(name, 0) + 1
    files = {"selected": [], "left-out": [], "excluded": [], "ambiguous": []}
    plan = {}
    for identity, exe, name, kind in tests:
        # The target is named only where the path alone would not say which test is meant.
        shown = f"{name} [{identity}]" if counts[name] > 1 else name
        if kind == "tool":
            files["left-out"].append(shown)
        elif kind == "ambiguous":
            files["ambiguous"].append(shown)
        elif exclude and exclude in name:
            files["excluded"].append(shown)
        elif only in name:
            files["selected"].append(shown)
            entry = plan.setdefault(os.path.realpath(exe), {"id": identity, "tests": []})
            entry["tests"].append(name)
    for stem, lines in files.items():
        write_lines(out_dir, stem + ".txt", lines)
    write_plan(out_dir, plan)
    if files["ambiguous"]:
        print("cannot tell whether these are checks or tools:", file=sys.stderr)
        print("\n".join(files["ambiguous"]), file=sys.stderr)
        sys.exit(1)


def write_plan(out_dir, plan):
    with open(os.path.join(out_dir, "plan.json"), "w", encoding="utf-8") as handle:
        json.dump(plan, handle, indent=1)


def runner_marker(exe):
    folder = os.environ["CARGO_MANIFEST_DIR"]
    features = os.environ.get(FEATURES_ENV)
    if features is None:
        return f"== check-target {folder}\t{exe}"
    exe = os.path.realpath(shutil.which(exe) or exe)
    digest = hashlib.sha256()
    with open(exe, "rb") as binary:
        for block in iter(lambda: binary.read(1 << 20), b""):
            digest.update(block)
    return f"== check-target {folder}\t{exe}\t{features}\t{digest.hexdigest()}"


def runner(plan_path, exe, args):
    sys.stdout.reconfigure(encoding="utf-8")
    print(runner_marker(exe), flush=True)
    command = [exe, *args]
    if plan_path != "-":
        with open(plan_path, encoding="utf-8") as handle:
            entry = json.load(handle).get(os.path.realpath(exe))
        if not entry or not entry["tests"]:
            return 0
        command += ["--exact", *entry["tests"]]
    # CHECK_RUNNER_PRINT: the tests of this script see the command instead of running it.
    if os.environ.get("CHECK_RUNNER_PRINT"):
        print("exec " + json.dumps(command))
        return 0
    return call_recording_receipts(command)


def call_recording_receipts(command):
    """Give this invocation private receipt files, then produce one counted record of both."""
    count = 0
    with tempfile.TemporaryDirectory(prefix="check-evidence-") as directory:
        records = {SKIP_RECORD_ENV: "skip", REACHED_RECORD_ENV: "reached"}
        paths = {key: os.path.join(directory, kind) for key, kind in records.items()}
        for path in paths.values():
            with open(path, "x", encoding="utf-8"):
                pass
        code = subprocess.call(command, env={**os.environ, **paths})
        for key, kind in records.items():
            with open(paths[key], encoding="utf-8") as written:
                for row in written.read().splitlines():
                    print(f"== check-{kind} {row}")
                    count += 1
    print(f"== check-receipts {count}", flush=True)
    return code


def remaining(out_dir, log):
    with open(os.path.join(out_dir, "plan.json"), encoding="utf-8") as handle:
        plan = json.load(handle)
    stalled = []
    for _, exe, _, _, _, lines in listed_targets(log):
        entry = plan.get(os.path.realpath(exe))
        if not entry:
            continue
        finished = {m.group(1) for m in map(RESULT.match, lines) if m}
        running = {m.group(1) for m in map(SLOW.match, lines) if m} - finished
        stalled += [f"{name} [{entry['id']}]" for name in sorted(running)]
        entry["tests"] = [t for t in entry["tests"] if t not in finished | running]
    with open(os.path.join(out_dir, "stalled.txt"), "a", encoding="utf-8") as handle:
        handle.writelines(line + "\n" for line in stalled)
    write_plan(out_dir, plan)
    # Without a test named as running, the next run would stall the same way.
    print(sum(len(e["tests"]) for e in plan.values()) if stalled else 0)


def signoff_cases(spec):
    with open(spec, encoding="utf-8") as handle:
        rows = [line.split() for line in handle if line.strip() and not line.startswith("#")]
    if not rows or any(len(row) != 4 or row[2] not in ("case", "family", "conditional") for row in rows):
        sys.exit(f"{spec}: every row is TARGET FEATURES case|family|conditional NAME")
    for target, features, kind, name in rows:
        if kind == "conditional" and not any(
                (owner, selected) == (target, features)
                and ((mode == "case" and name == wanted)
                     or (mode == "family" and name.startswith(wanted)))
                for owner, selected, mode, wanted in rows):
            sys.exit(f"{spec}: conditional test {target} {name} has no case or family")
    return rows


def run_receipts(lines):
    """The results and named receipts from exactly one invocation of a test executable."""
    results, skipped, reached = {}, {}, set()
    problems, count, pending, footer = [], 0, None, None
    for line in lines:
        result, skip = RESULT.match(line), SKIP_ROW.match(line)
        reached_row, receipt = REACHED_ROW.match(line), RECEIPTS.match(line)
        interrupted = INTERRUPTED_SKIP.match(line)
        finished = result.groups() if result else None
        if pending is not None and line in ("ok", "FAILED", "ignored"):
            finished, pending = (pending, line), None
        if finished:
            test, state = finished
            if footer is not None:
                problems.append(f"test result followed the closing receipt count: {test}")
            if test in results:
                problems.append(f"duplicate test result: {test}")
            results[test] = state.split(",")[0]
        elif interrupted:
            if pending is not None:
                problems.append(f"no result after the skip that interrupted {pending}")
            pending = interrupted.group(1)
        elif skip or reached_row:
            count += 1
            if footer is not None:
                problems.append("a test receipt followed the closing count")
            if skip:
                skipped[skip.group(1)] = skip.group(2)
            elif reached_row.group(1) in reached:
                problems.append(f"duplicate reached receipt: {reached_row.group(1)}")
            else:
                reached.add(reached_row.group(1))
        elif receipt:
            if footer is not None:
                problems.append("more than one closing receipt count")
            footer = int(receipt.group(1))
        elif line.startswith(("== check-skip", "== check-reached", "== check-receipts")):
            problems.append(f"malformed test receipt: {line}")
    if pending is not None:
        problems.append(f"no result after the skip that interrupted {pending}")
    if footer is None:
        problems.append("no skip receipt for this executable")
    elif footer != count:
        problems.append(f"receipt count {footer} does not match {count} test rows")
    return results, skipped, reached, problems


def signoff_targets(log):
    """All sections in one log, grouped by the requested target and feature label."""
    found = {}
    for identity, exe, _, features, digest, lines in listed_targets(log):
        found.setdefault((identity, features), []).append((exe, digest, lines))
    return found


def signoff_state(case, conditional, results, skipped, reached):
    state = results.get(case)
    if state == "ok" and case in skipped:
        return f"skipped ({skipped[case]})"
    if state == "ok" and case in conditional and case not in reached:
        return "missing reached receipt"
    return state


def signoff_target(target, listed_sections, run_sections, rows):
    conditional = {name for kind, name in rows if kind == "conditional"}
    required = [(kind, name) for kind, name in rows if kind != "conditional"]
    if not listed_sections:
        for _, name in required:
            yield f"{target} {name}: no test listed"
        return
    if len(listed_sections) != 1:
        yield f"{target}: listing names more than one executable section"
        return
    exe, digest, lines = listed_sections[0]
    names = set(listed_names(lines))
    matches = [lines for path, stamp, lines in run_sections if (path, stamp) == (exe, digest)]
    if len(matches) > 1:
        yield f"{target}: run has more than one section for {exe}"
        return
    results, skipped, reached, problems = run_receipts(matches[0]) if matches else ({}, {}, set(), [])
    for why in problems:
        yield f"{target} [{exe}]: {why}"
    for test in sorted((set(skipped) | reached) - names):
        yield f"{target}: a receipt of {test!r} belongs to no listed test"
    for test in sorted(reached & set(skipped)):
        yield f"{target}: {test} has both a reached and a skipped receipt"
    for test in sorted(conditional - names):
        yield f"{target} {test}: conditional test was not listed"
    for kind, name in required:
        if kind == "case":
            cases = [name] if name in names else []
        else:
            cases = sorted(n for n in names if n.startswith(name))
        if not cases:
            yield f"{target} {name}: no test listed"
            continue
        states = [signoff_state(case, conditional, results, skipped, reached) for case in cases]
        for case, state in zip(cases, states):
            if state is None:
                yield f"{target} {case}: listed but not completed by this executable"
            elif state in ("FAILED", "missing reached receipt") or (kind == "case" and state != "ok"):
                yield f"{target} {case}: {state}"
        if kind == "family" and "ok" not in states:
            yield f"{target} {name}: no test of the family passed"


def signoff_problems(rows, listing, run):
    listed, ran = signoff_targets(listing), signoff_targets(run)
    wanted = {}
    for target, features, kind, name in rows:
        wanted.setdefault((target, features), []).append((kind, name))
    for (target, features), cases in wanted.items():
        key = (target, features)
        yield from signoff_target(target, listed.get(key, ()), ran.get(key, ()), cases)


def linux_pin_cases(spec, step, features):
    with open(spec, encoding="utf-8") as handle:
        rows = [tuple(line.split()) for line in handle if line.strip() and not line.startswith("#")]
    if any(len(row) != 3 for row in rows) or len(set(rows)) != len(rows):
        sys.exit(f"{spec}: expected unique STEP TARGET NAME rows")
    cases = [(target, features, kind, name)
             for owner, target, name in rows if owner == step
             for kind in ("case", "conditional")]
    if not cases:
        sys.exit(f"{spec}: no Linux pin rows for step {step}")
    return cases


def check_signoff(rows, listing, run):
    problems = list(signoff_problems(rows, listing, run))
    for problem in problems:
        print(problem)
    if problems:
        sys.exit(1)
    print("every sign-off case ran and passed")


def signoff(spec, listing, run):
    check_signoff(signoff_cases(spec), listing, run)


def skips(log):
    with open(log, encoding="utf-8", errors="replace") as handle:
        lines = handle.read().splitlines()
    # A dict keeps each text once, in the order of the log.
    for text in dict.fromkeys(m.group(1) for m in map(SKIPPED.match, lines) if m):
        print(text)


def option(args, name):
    return args[args.index(name) + 1] if name in args else ""


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    cmd = sys.argv[1]
    if cmd == "features":
        features()
    elif cmd == "off-filters" and len(sys.argv) >= 4:
        off_filters(sys.argv[2], set(sys.argv[3:]))
    elif cmd == "runner" and len(sys.argv) >= 4:
        sys.exit(runner(sys.argv[2], sys.argv[3], sys.argv[4:]))
    elif cmd == "select" and len(sys.argv) >= 4:
        rest = sys.argv[4:]
        select(sys.argv[2], sys.argv[3], option(rest, "--only"), option(rest, "--exclude"))
    elif cmd == "remaining" and len(sys.argv) == 4:
        remaining(sys.argv[2], sys.argv[3])
    elif cmd == "signoff" and len(sys.argv) == 5:
        signoff(*sys.argv[2:])
    elif cmd == "pin-signoff" and len(sys.argv) == 7:
        spec, step, features, listing, run = sys.argv[2:]
        check_signoff(linux_pin_cases(spec, step, features), listing, run)
    elif cmd == "signoff-filters" and len(sys.argv) == 3:
        for _, _, kind, name in signoff_cases(sys.argv[2]):
            if kind != "conditional":
                print(name)
    elif cmd == "skips" and len(sys.argv) == 3:
        skips(sys.argv[2])
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
