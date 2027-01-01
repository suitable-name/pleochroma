"""The `branch-compare` half of scripts/coverage_tool.py (imported by it, not run by hand):
the totals of a branch inventory and the comparison of two of them."""

import json
from collections import Counter

SIDES = ("true", "false")


def ledger_totals(files):
    totals = {name: {"sides": 0, "hit": 0} for name in ("raw", "production", "test")}
    for entry in files.values():
        raw = entry["raw"].get("branches", {})
        totals["raw"]["sides"] += raw.get("count", 0)
        totals["raw"]["hit"] += raw.get("covered", 0)
        for c in entry["conditions"]:
            part = totals["test" if c["test"] else "production"]
            part["sides"] += 2
            part["hit"] += sum(c[side] > 0 for side in SIDES)
    totals["unknown_files"] = sum(e["detail"] == "unknown" for e in files.values())
    return totals


def read_ledger(path, problems):
    with open(path, encoding="utf-8") as f:
        ledger = json.load(f)
    if ledger.get("format") != "pleochroma-branch-inventory":
        raise ValueError(f"{path} is not a branch inventory")
    conditions = {}
    for file, entry in ledger["files"].items():
        for c in entry["conditions"]:
            key = (file, c["function"], c["condition"], c["ordinal"])
            if key in conditions:
                problems.append(f"inconsistent ledger {path}: {key} appears twice")
            conditions[key] = c
    if ledger_totals(ledger["files"]) != ledger["totals"]:
        problems.append(f"inconsistent ledger {path}: its totals do not match its records")
    return ledger, conditions


class Justifications:
    """The documented exceptions of a comparison; each needs a reason and must be used."""

    FIELDS = ("file", "function", "condition", "ordinal")

    def __init__(self, path):
        self.entries = []
        if path:
            with open(path, encoding="utf-8") as f:
                self.entries = json.load(f)["entries"]
        for entry in self.entries:
            if not str(entry.get("reason", "")).strip() or "file" not in entry:
                raise ValueError(f"a justification needs a file and a reason: {entry}")
        self.used = set()

    def find(self, kind, key):
        for number, entry in enumerate(self.entries):
            if entry["kind"] == kind and all(
                    name not in entry or (index < len(key) and entry[name] == key[index])
                    for index, name in enumerate(self.FIELDS)):
                self.used.add(number)
                return entry
        return None

    def moved(self, key):
        entry = self.find("moved", key)
        if not entry:
            return key
        return tuple(entry["to"].get(name, key[index])
                     for index, name in enumerate(self.FIELDS[:len(key)]))

    def unused(self):
        return [e for n, e in enumerate(self.entries) if n not in self.used]


def compare_files(before, after, why, problems):
    for path, old in before["files"].items():
        new = after["files"].get(why.moved((path,))[0])
        if new is None:
            if not why.find("removed", (path,)):
                problems.append(f"missing file: {path}")
            continue
        if old["detail"] == "known" and new["detail"] != "known":
            problems.append(f"lost detail: {path} is now {new['detail']} ({new['reason']})")
        if new["test_file"] and not old["test_file"] and not why.find("reclassified", (path,)):
            problems.append(f"reclassified as test: {path}")


def compare_functions(before, after, why, problems):
    now = {(p, f["name"]): f for p, e in after["files"].items() for f in e["functions"]}
    for path, entry in before["files"].items():
        for old in entry["functions"]:
            if old["test"]:
                continue
            key = (path, old["name"])
            new = now.get(why.moved(key))
            if new is None:
                if not why.find("removed", key):
                    problems.append(f"missing function: {path} {old['name']}")
            elif new["test"]:
                if not why.find("reclassified", key):
                    problems.append(f"reclassified as test: {path} {old['name']}")
            elif old["executed"] and not new["executed"]:
                problems.append(f"function no longer executed: {path} {old['name']}")


def compare_conditions(old, new, why, problems):
    """Lost outcomes, reclassifications and new misses; returns the production outcomes of the
    new run that are still missed."""
    matched = set()
    for key, was in old.items():
        target = why.moved(key)
        now = new.get(target)
        name = f"{key[0]} {key[1]} `{key[2]}` #{key[3]}"
        if now is None:
            if any(was[s] for s in SIDES) and not why.find("removed", key):
                problems.append(f"lost condition: {name} had covered outcomes and is gone")
            continue
        matched.add(target)
        lost = [s for s in SIDES if was[s] and not now[s]]
        if lost:
            problems.append(f"lost hit side: {name} no longer {' or '.join(lost)}")
        if now["test"] and not was["test"] and not why.find("reclassified", key):
            problems.append(f"reclassified as test: {name}")
    remaining = 0
    for key, now in new.items():
        missed = [s for s in SIDES if not now[s] and not now["test"]]
        remaining += len(missed)
        if missed and key not in matched and not why.find("new-miss", key):
            problems.append(f"newly uncovered: {key[0]} {key[1]} `{key[2]}` #{key[3]} "
                            f"never {' or '.join(missed)}")
    return remaining


def compare_inputs(before, after, problems):
    """Both runs must be sound and alike; a run with a profile warning proves nothing."""
    for name, ledger in (("before", before), ("after", after)):
        problems += [f"invalid input {name}: {line}" for line in ledger["warnings"]]
    for key in ("invocation", "toolchain", "tool"):
        if before[key] != after[key]:
            problems.append(f"different {key}: {before[key]!r} and {after[key]!r}")
    for path, old in before["files"].items():
        new = after["files"].get(path)
        if new is None:
            continue
        if new["unmatched"] > old["unmatched"]:
            problems.append(f"records fewer than llvm-cov counts: {path}")
        ran = lambda entry: Counter(c["function"] for c in entry["closures"] if c["executed"])
        # A function that is test code now answers for its closures itself (reclassified).
        tests = {f["name"] for f in new["functions"] if f["test"]}
        problems += [f"closure no longer executed: {path} in {function}"
                     for function in ran(old) - ran(new) if function not in tests]


def branch_compare(args):
    problems = []
    before, old = read_ledger(args.before, problems)
    after, new = read_ledger(args.after, problems)
    why = Justifications(args.justify)
    if before["folder"] != after["folder"]:
        problems.append(f"different folders: {before['folder']} and {after['folder']}")
    problems += [f"missing test target: {t}"
                 for t in sorted(set(before["targets"]) - set(after["targets"]))]
    problems += [f"failed test in the new run: {t}" for t in after["failed"]]
    if not after["tests"]:
        problems.append("the new run ran no test")
    compare_inputs(before, after, problems)
    compare_files(before, after, why, problems)
    compare_functions(before, after, why, problems)
    remaining = compare_conditions(old, new, why, problems)
    problems += [f"unused justification: {entry}" for entry in why.unused()]
    for test in sorted(set(before["tests"]) - set(after["tests"])):
        print(f"note: test no longer in the run: {test}")
    for line in sorted(set(after["skips"])):
        print(f"note: {line}")
    for problem in problems:
        print(f"FAIL {problem}")
    print(f"{len(problems)} problems; {remaining} production outcomes still missed")
    return 1 if problems else 0
