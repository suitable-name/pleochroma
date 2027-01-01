#!/usr/bin/env python3
"""Helper of scripts/run_coverage.sh, and the branch inventory (standard library only).

Subcommands (run from the repository root):

  gaps --lcov FILE --out MD --json-out JSON [--top N] [--since-days N]
      Ranks the uncovered code. Reads an lcov file, groups it per crate, and scores every file as
      uncovered lines x crate weight x (1 + ln(1 + churn)); the churn is the lines added and removed
      in the git history of the last --since-days (default 180). The weight is 3 for the crates that
      parse untrusted input, talk over the network or store data (formats, net, vault, dispatch,
      render-jobs, library-mirror, update), 2 for the engine, editor and app logic, 1 for the rest.
      Writes a Markdown report (totals, per-crate table, the top --top files, default 60, with their
      uncovered line ranges) and the same data as JSON.

  wgsl [--out MD]
      LLVM cannot see WGSL. Lists every @compute entry point of the shader sources and the GPU test
      files that name it. A heuristic: a name in a test file is no proof of an equivalence test, a
      missing name is a lead. Always exits 0.

  ratchet --summary FILE --baseline FILE [--update] [--tolerance PP]
      Compares the line coverage per crate of a `cargo llvm-cov report --json --summary-only` file
      with the baseline and exits 1 when a crate lost more than PP percentage points (default 0.1).
      A missing baseline, or --update, writes the baseline from the summary and exits 0.

  branch-inventory --export FILE --source DIR --log FILE... --out JSON [--report MD] [--rows FILE]
                   [--owners FILE] [--profiles DIR] [--toolchain FILE] [--invocation TEXT]
                   [--revision TEXT] [--expect-passed N] [--expect-ignored N]
      Reads a detailed export (`cargo llvm-cov report --branch --json`, not summary-only) and writes
      the ledger of every branch condition below DIR: file, function, condition text, both
      outcome counts, production or test by source span, beside llvm-cov's own file totals. A file
      or detail the export lacks is `unknown`, never covered. The logs of the test run name the
      targets, the tests, the skipped ones and profile mismatch warnings (give the report step's
      output as a log too). --profiles lists the raw profiles and test binaries and rejects stale
      ones, --rows sums llvm-cov's totals over the listed files and reconciles them with an earlier
      report's figures, --owners assigns each gap to a step. Exits 1 (the ledger is still written)
      on a warning, an unreconciled figure, an unowned gap or an unexpected test count.

  branch-compare --before JSON --after JSON [--justify FILE]
      Exits 1 on a lost hit side, a missing file, function or test target, lost detail, a new
      uncovered production outcome or production reclassified as test. --justify lists the
      documented exceptions: {"entries": [{"kind": "moved" | "removed" | "reclassified" | "new-miss",
      "file": ..., "function": ..., "condition": ..., "ordinal": ..., "to": {...}, "reason": ...}]}.
"""

import argparse
import bisect
import hashlib
import json
import math
import os
import re
import subprocess
import sys
from collections import defaultdict

sys.dont_write_bytecode = True  # no __pycache__ in scripts/
from coverage_compare import SIDES, branch_compare, ledger_totals
from coverage_evidence import assign_gaps, profile_inventory, read_logs, reconcile_rows

HIGH = {
    "pleochroma-formats", "pleochroma-net", "pleochroma-vault", "pleochroma-dispatch",
    "pleochroma-render-jobs", "pleochroma-library-mirror", "pleochroma-update",
}
MEDIUM = {
    "pleochroma", "pleochroma-cut-core", "pleochroma-editor", "pleochroma-solid",
    "pleochroma-web-core", "pleochroma-mobile-core", "pleochroma-worker", "pleochroma-cli",
    "pleochroma-converter",
}
PACKAGE = re.compile(r"^(?:crates|apps)/([^/]+)/")


def weight(package):
    if package in HIGH:
        return 3
    if package in MEDIUM:
        return 2
    return 1


def rel(path):
    """The path relative to the working directory, with forward slashes."""
    path = path.replace("\\", "/")
    cwd = os.getcwd().replace("\\", "/").rstrip("/") + "/"
    if path.startswith(cwd):
        path = path[len(cwd):]
    return path


def package_of(path):
    m = PACKAGE.match(rel(path))
    return m.group(1) if m else "other"


def parse_lcov(path):
    files = {}
    cur = None
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            line = line.rstrip("\n")
            if line.startswith("SF:"):
                cur = {"path": rel(line[3:]), "lines": {}, "fn": [0, 0], "br": [0, 0]}
                files[cur["path"]] = cur
            elif cur is None:
                continue
            elif line.startswith("DA:"):
                parts = line[3:].split(",")
                number, count = int(parts[0]), int(parts[1])
                cur["lines"][number] = cur["lines"].get(number, 0) + count
            elif line.startswith("FNF:"):
                cur["fn"][0] = int(line[4:])
            elif line.startswith("FNH:"):
                cur["fn"][1] = int(line[4:])
            elif line.startswith("BRF:"):
                cur["br"][0] = int(line[4:])
            elif line.startswith("BRH:"):
                cur["br"][1] = int(line[4:])
            elif line == "end_of_record":
                cur = None
    return files


def ranges(uncovered):
    """Merges the uncovered line numbers (gaps of up to 2 lines are bridged) and keeps runs of 3+."""
    out = []
    start = prev = None
    for n in sorted(uncovered):
        if start is None:
            start = prev = n
        elif n - prev <= 3:
            prev = n
        else:
            out.append((start, prev))
            start = prev = n
    if start is not None:
        out.append((start, prev))
    return [r for r in out if r[1] - r[0] + 1 >= 3]


def churn(days):
    totals = defaultdict(int)
    try:
        text = subprocess.check_output(
            ["git", "log", f"--since={days}.days", "--numstat", "--format="],
            text=True, stderr=subprocess.DEVNULL, errors="replace")
    except (OSError, subprocess.CalledProcessError):
        return totals
    for line in text.splitlines():
        parts = line.split("\t")
        if len(parts) == 3 and parts[0].isdigit() and parts[1].isdigit():
            totals[parts[2]] += int(parts[0]) + int(parts[1])
    return totals


def pct(part, whole):
    return 100.0 * part / whole if whole else 0.0


def gaps(args):
    files = parse_lcov(args.lcov)
    changes = churn(args.since_days)
    per_file = []
    crates = defaultdict(lambda: {"lines": 0, "covered": 0, "fn": [0, 0], "br": [0, 0], "score": 0.0})
    for path, data in files.items():
        pkg = package_of(path)
        total = len(data["lines"])
        covered = sum(1 for c in data["lines"].values() if c > 0)
        missing = [n for n, c in data["lines"].items() if c == 0]
        c = changes.get(path, 0)
        score = len(missing) * weight(pkg) * (1 + math.log(1 + c))
        per_file.append({
            "path": path, "crate": pkg, "lines": total, "covered": covered,
            "uncovered": len(missing), "churn": c, "score": round(score, 1),
            "ranges": [[a, b] for a, b in ranges(missing)],
        })
        agg = crates[pkg]
        agg["lines"] += total
        agg["covered"] += covered
        agg["score"] += score
        for key in ("fn", "br"):
            agg[key][0] += data[key][0]
            agg[key][1] += data[key][1]
    per_file.sort(key=lambda r: -r["score"])
    crate_rows = sorted(crates.items(), key=lambda kv: -kv[1]["score"])
    all_lines = sum(a["lines"] for a in crates.values())
    all_cov = sum(a["covered"] for a in crates.values())

    md = ["# Coverage gaps", "",
          f"Lines: {all_cov} of {all_lines} covered ({pct(all_cov, all_lines):.1f} %). "
          f"Files: {len(per_file)}. Churn window: {args.since_days} days.", "",
          "Score = uncovered lines x crate weight x (1 + ln(1 + churn)). A high score is a place where "
          "an untested bug is likely and costly.", "",
          "## Per crate", "",
          "| crate | weight | lines % | functions % | branches % | uncovered lines | score |",
          "| --- | --- | --- | --- | --- | --- | --- |"]
    for pkg, a in crate_rows:
        fn = f"{pct(a['fn'][1], a['fn'][0]):.1f}" if a["fn"][0] else "-"
        br = f"{pct(a['br'][1], a['br'][0]):.1f}" if a["br"][0] else "-"
        md.append(f"| {pkg} | {weight(pkg)} | {pct(a['covered'], a['lines']):.1f} | {fn} | {br} | "
                  f"{a['lines'] - a['covered']} | {a['score']:.0f} |")
    md += ["", f"## Top {args.top} files", "",
           "| file | crate | uncovered | churn | score | first uncovered ranges |",
           "| --- | --- | --- | --- | --- | --- |"]
    for r in per_file[:args.top]:
        shown = ", ".join(f"L{a}-L{b}" for a, b in r["ranges"][:8]) or "-"
        md.append(f"| {r['path']} | {r['crate']} | {r['uncovered']} | {r['churn']} | "
                  f"{r['score']} | {shown} |")
    with open(args.out, "w", encoding="utf-8") as f:
        f.write("\n".join(md) + "\n")
    payload = {
        "lines": all_lines, "covered": all_cov,
        "crates": {pkg: {"lines": a["lines"], "covered": a["covered"],
                         "weight": weight(pkg), "score": round(a["score"], 1)}
                   for pkg, a in crate_rows},
        "files": per_file,
    }
    with open(args.json_out, "w", encoding="utf-8") as f:
        json.dump(payload, f, indent=1)
    print(f"{all_cov}/{all_lines} lines covered ({pct(all_cov, all_lines):.1f} %); {args.out}")


COMPUTE = re.compile(r"@compute\b[^{;]*?\bfn\s+(\w+)")
FN = re.compile(r"\bfn\s+\w+")
TEST_DIRS = [
    "crates/pleochroma/tests",
    "crates/pleochroma/examples/gpu_equivalence_harness",
    "crates/pleochroma/src/renderer/gpu",
    "apps/pleochroma-web-gpu/src",
]
TEST_NAME_HINTS = ("check", "test", "z_stats", "zoned_cases", "self_check")


def walk(root, suffix):
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [d for d in dirnames if d not in ("target", ".git")]
        for name in filenames:
            if name.endswith(suffix):
                yield os.path.join(dirpath, name).replace("\\", "/")


def wgsl(args):
    shaders = {}
    fn_total = 0
    for path in walk("crates/pleochroma/src/renderer/shaders", ".wgsl"):
        text = open(path, encoding="utf-8", errors="replace").read()
        fn_total += len(FN.findall(text))
        for name in COMPUTE.findall(text):
            shaders.setdefault(name, path)
    test_files = {}
    for root in TEST_DIRS:
        for path in walk(root, ".rs"):
            in_gpu_src = path.startswith("crates/pleochroma/src/renderer/gpu")
            in_web = path.startswith("apps/pleochroma-web-gpu")
            if in_gpu_src or in_web:
                base = os.path.basename(path)
                if not any(h in base for h in TEST_NAME_HINTS) and "tests" not in path.split("/"):
                    continue
            test_files[path] = open(path, encoding="utf-8", errors="replace").read()
    rows, unreferenced = [], []
    for name, shader in sorted(shaders.items()):
        hits = sorted(p for p, t in test_files.items() if re.search(rf"\b{re.escape(name)}\b", t))
        rows.append((name, shader, hits))
        if not hits:
            unreferenced.append(name)
    md = ["# WGSL entry points and the GPU tests that name them", "",
          "LLVM coverage cannot see WGSL. This is a heuristic: a test file that mentions an entry point "
          "name is not proof of an equivalence test; an unreferenced entry point is a lead.", "",
          f"{len(shaders)} compute entry points, {fn_total} WGSL functions in total, "
          f"{len(unreferenced)} entry points without a mention.", "",
          "| entry point | shader | test files naming it |", "| --- | --- | --- |"]
    for name, shader, hits in rows:
        md.append(f"| {name} | {shader} | {', '.join(hits) if hits else '**none**'} |")
    if unreferenced:
        md += ["", "## Unreferenced", ""] + [f"- {n}" for n in unreferenced]
    text = "\n".join(md) + "\n"
    if args.out:
        with open(args.out, "w", encoding="utf-8") as f:
            f.write(text)
    print(f"{len(shaders)} entry points, {len(unreferenced)} unreferenced")


def crate_percentages(summary_path):
    data = json.load(open(summary_path, encoding="utf-8"))
    agg = defaultdict(lambda: [0, 0])
    for export in data.get("data", []):
        for f in export.get("files", []):
            lines = f.get("summary", {}).get("lines", {})
            pkg = package_of(f["filename"])
            agg[pkg][0] += lines.get("count", 0)
            agg[pkg][1] += lines.get("covered", 0)
    return {pkg: {"lines": c, "covered": v, "percent": round(pct(v, c), 3)}
            for pkg, (c, v) in agg.items()}


def ratchet(args):
    now = crate_percentages(args.summary)
    if args.update or not os.path.isfile(args.baseline):
        os.makedirs(os.path.dirname(os.path.abspath(args.baseline)), exist_ok=True)
        with open(args.baseline, "w", encoding="utf-8") as f:
            json.dump(now, f, indent=1, sort_keys=True)
        print(f"baseline written: {args.baseline} ({len(now)} crates)")
        return 0
    before = json.load(open(args.baseline, encoding="utf-8"))
    print(f"{'crate':32} {'baseline %':>10} {'now %':>8} {'change':>8}")
    lost = []
    for pkg in sorted(set(before) | set(now)):
        old = before.get(pkg, {}).get("percent")
        new = now.get(pkg, {}).get("percent")
        if old is None or new is None:
            print(f"{pkg:32} {'-' if old is None else old:>10} {'-' if new is None else new:>8} {'new/gone':>8}")
            continue
        delta = new - old
        print(f"{pkg:32} {old:10.2f} {new:8.2f} {delta:+8.2f}")
        if delta < -args.tolerance:
            lost.append(pkg)
    if lost:
        print(f"ratchet: coverage dropped in {', '.join(lost)}")
        return 1
    print("ratchet: no crate lost coverage")
    return 0


# Comments, string contents and character literals: blanked before the source is read by shape.
LEXEME = re.compile(
    r"//[^\n]*|/\*|(?<![A-Za-z0-9_])(?:br|cr|r)(#*)\"|\"(?:\\.|[^\"\\])*\""
    r"|'(?:\\[^\n][^'\n]*|[^\\'\n\x80-\xff]|[\xc0-\xff][\x80-\xbf]{1,3})'", re.S)
COMMENT_MARK = re.compile(r"/\*|\*/")
FUNCTION = re.compile(r"\bfn\s+(\w+)")
CONTAINER = re.compile(
    r"^[ \t]*(?:pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?(?:(?:mod|trait)\s+(\w+)|(impl\b))", re.M)
KEYWORD_ITEM = re.compile(
    r"(?:pub(?:\([^)]*\))?\s+)?(?:(?:const|async|unsafe)\s+)*"
    r"(?:fn|mod|struct|impl|enum|trait|use|static|const|type|if|for|while|match|loop|let|macro_rules|thread_local)\b")
MODULE_FILE = re.compile(r"\bmod\s+(\w+)\s*;")


def blank(source):
    """`source` with every comment and literal replaced by spaces; lines and columns stay."""
    out, position = [], 0
    while True:
        found = LEXEME.search(source, position)
        if not found:
            return "".join(out) + source[position:]
        start, end = found.span()
        if found.group() == "/*":
            depth = 1
            while depth:
                mark = COMMENT_MARK.search(source, end)
                if not mark:
                    end = len(source)
                    break
                depth += 1 if mark.group() == "/*" else -1
                end = mark.end()
        elif found.group(1) is not None:
            close = source.find('"' + found.group(1), end)
            end = len(source) if close < 0 else close + 1 + len(found.group(1))
        out.append(source[position:start])
        out.append(re.sub(r"[^\n]", " ", source[start:end]))
        position = end


def closing(text, opening):
    """The position just after the bracket that closes the one at `opening`."""
    depth = 0
    for index in range(opening, len(text)):
        if text[index] in "([{":
            depth += 1
        elif text[index] in ")]}":
            depth -= 1
            if depth == 0:
                return index + 1
    return len(text)


def item_end(text, start):
    """Where the item, field, arm or statement that starts at `start` ends."""
    commas = not KEYWORD_ITEM.match(text, start)
    index, depth = start, 0
    while index < len(text):
        char = text[index]
        if char in "([":
            depth += 1
        elif char in ")]":
            depth -= 1
            if depth < 0:
                return index
        elif depth == 0 and (char == ";" or (char == "," and commas)):
            return index + 1
        elif depth == 0 and char == "}":
            return index
        elif depth == 0 and char == "{":
            index = closing(text, index)
            if not text[index:index + 200].lstrip().startswith(("else", "=>")):
                return index
            continue
        index += 1
    return len(text)


def test_spans(text):
    """The spans of the items behind `#[cfg(test)]` (and `cfg(all(test, ..))`) and `#[test]`."""
    spans = []
    for found in re.finditer(r"#(!?)\[", text):
        end = closing(text, found.end() - 1)
        attribute = text[found.end():end - 1].strip()
        positive = re.sub(r"\bnot\s*\([^()]*\)", "", attribute)
        if not (attribute == "test" or re.match(r"cfg\s*\(", attribute) and re.search(r"\btest\b", positive)):
            continue
        if found.group(1):
            return [(0, len(text))]
        start = end
        while True:
            start += len(text[start:]) - len(text[start:].lstrip())
            if not text.startswith("#[", start):
                break
            start = closing(text, start + 1)
        spans.append((found.start(), item_end(text, start)))
    return spans


def body_of(text, start):
    """The position of the `{` that opens the item at `start`, or None for a declaration."""
    depth = 0
    for index in range(start, len(text)):
        char = text[index]
        if char in "([":
            depth += 1
        elif char in ")]":
            depth -= 1
        elif depth == 0 and char in "{;":
            return index if char == "{" else None
    return None


def source_functions(text):
    """Every function with a body: its path in the file and its spans."""
    scopes = []
    for found in CONTAINER.finditer(text):
        opening = body_of(text, found.end())
        if opening is not None:
            name = found.group(1) or " ".join(text[found.start(2):opening].split())
            scopes.append((found.start(), closing(text, opening), name, None))
    for found in FUNCTION.finditer(text):
        opening = body_of(text, found.end())
        if opening is not None:
            scopes.append((found.start(), closing(text, opening), found.group(1), opening))
    scopes.sort(key=lambda s: s[0])
    functions, seen = [], defaultdict(int)
    for start, end, name, opening in scopes:
        if opening is None:
            continue
        outer = [s[2] for s in scopes if s[0] < start and s[1] >= end]
        path = "::".join(outer + [name])
        seen[path] += 1
        if seen[path] > 1:
            path = f"{path}#{seen[path]}"
        functions.append({"name": path, "start": start, "end": end, "body": opening})
    return functions


class Source:
    """One source file, read as bytes (llvm-cov's columns count bytes)."""

    def __init__(self, path):
        with open(path, "rb") as f:
            data = f.read()
        self.sha256 = hashlib.sha256(data.replace(b"\r\n", b"\n")).hexdigest()
        self.raw = data.decode("latin-1")
        self.text = blank(self.raw)
        self.starts = [0] + [m.end() for m in re.finditer("\n", self.raw)]
        self.functions = source_functions(self.text)
        self.tests = test_spans(self.text)
        self.test_file = False

    def offset(self, line, column):
        if not 1 <= line <= len(self.starts):
            raise ValueError(f"line {line} is past the end: the source is not the measured one")
        return self.starts[line - 1] + column - 1

    def line(self, offset):
        return bisect.bisect_right(self.starts, offset)

    def is_test(self, offset):
        return self.test_file or any(a <= offset < b for a, b in self.tests)

    def function_at(self, offset):
        inside = [f for f in self.functions if f["start"] <= offset < f["end"]]
        return max(inside, key=lambda f: f["start"])["name"] if inside else "<module>"

    def snippet(self, start, end):
        return " ".join(self.raw[start:end].encode("latin-1").decode("utf-8", "replace").split())


def read_sources(folder):
    """The `.rs` files below `folder`, with the test files marked: the modules declared behind
    `cfg(test)` (and theirs), test folders and `tests.rs`, `*_test.rs`, `*_tests.rs`."""
    sources = {rel(os.path.abspath(p)): Source(p) for p in walk(folder, ".rs")}
    if not sources:
        raise ValueError(f"no Rust source below {folder}")
    for path, source in sources.items():
        parts = path.split("/")
        source.test_file = bool({"tests", "benches", "examples"} & set(parts[:-1])
                                or re.search(r"(^|_)tests?\.rs$", parts[-1]))
    changed = True
    while changed:
        changed = False
        for path, source in sources.items():
            directory, name = os.path.split(path)
            if name not in ("mod.rs", "lib.rs", "main.rs"):
                directory = f"{directory}/{name[:-3]}"
            for found in MODULE_FILE.finditer(source.text):
                if not source.is_test(found.start()):
                    continue
                for child in (f"{directory}/{found.group(1)}.rs", f"{directory}/{found.group(1)}/mod.rs"):
                    if child in sources and not sources[child].test_file:
                        sources[child].test_file = changed = True
    return sources


def read_export(path, sources):
    """The export's records that belong to `sources`: file totals, branch outcomes by span
    (summed over instantiations) and the function records by file."""
    with open(path, encoding="utf-8") as f:
        export = json.load(f)
    if export.get("type") != "llvm.coverage.json.export":
        raise ValueError(f"{path} is not an llvm-cov JSON export")

    def known(name):
        name = name.replace("\\", "/")
        return next((p for p in sources if name == p or name.endswith("/" + p)), None)

    summaries, branches, records = {}, {}, defaultdict(list)
    for data in export["data"]:
        if "functions" not in data:
            raise ValueError(f"{path} has no function records: export without --summary-only")
        for function in data["functions"]:
            names = [known(n) for n in function["filenames"]]
            for region in function.get("branches", []):
                file = names[region[6]]
                if file and region[8] in (4, 6):
                    total = branches.setdefault((file, *region[:4]), [0, 0])
                    total[0] += region[4]
                    total[1] += region[5]
            first = {}
            for region in function.get("regions", []):
                file = names[region[5]]
                if file and region[7] == 0:
                    at = (region[0], region[1])
                    first[file] = min(first.get(file, at), at)
            for file, at in first.items():
                records[file].append((at, function["count"]))
        seen = set()
        for entry in data.get("files", []):
            file = known(entry["filename"])
            if not file:
                continue
            if file in seen:
                raise ValueError(f"{path} lists {file} twice")
            seen.add(file)
            summaries[file] = entry["summary"]
            extra = [(file, region) for region in entry.get("branches", [])]
            for expansion in entry.get("expansions", []):
                extra += [(known(expansion["filenames"][r[6]]), r) for r in expansion.get("branches", [])]
            for owner, region in extra:
                if owner and region[8] in (4, 6):
                    branches.setdefault((owner, *region[:4]), [region[4], region[5]])
    version = {"export": export.get("version"), "cargo_llvm_cov": export.get("cargo_llvm_cov", {}).get("version")}
    return version, summaries, branches, records


def file_entry(path, source, summary, branches, records):
    spans = sorted((key[1:], counts) for key, counts in branches.items() if key[0] == path)
    conditions, seen = [], defaultdict(int)
    for (line, column, end_line, end_column), (yes, no) in spans:
        start = source.offset(line, column)
        function = source.function_at(start)
        text = source.snippet(start, source.offset(end_line, end_column))
        seen[(function, text)] += 1
        conditions.append({"function": function, "condition": text, "ordinal": seen[(function, text)],
                           "span": [line, column, end_line, end_column], "test": source.is_test(start),
                           "true": yes, "false": no})
    functions, matched = [], set()
    for function in source.functions:
        first, last = source.line(function["start"]), function["body"]
        own = [(at, count) for at, count in records
               if source.starts[first - 1] <= source.offset(*at) <= last]
        matched.update(at for at, _ in own)
        counts = [count for _, count in own]
        functions.append({"name": function["name"], "line": first, "test": source.is_test(function["start"]),
                          "executed": any(counts) if counts else None,
                          "conditions": sum(c["function"] == function["name"] for c in conditions)})
    # A record that starts inside a body is a closure (or comes from a macro of the file).
    inner = defaultdict(bool)
    for at, count in records:
        if at not in matched:
            inner[at] = inner[at] or count > 0
    closures = [{"at": list(at), "function": source.function_at(source.offset(*at)), "executed": ran}
                for at, ran in sorted(inner.items()) if not source.is_test(source.offset(*at))]
    detail, reason = "known", ""
    if summary is None:
        detail, reason = ("unknown", "not in the export") if source.functions else ("no-code", "")
    elif summary.get("branches") is None:
        detail, reason = "unknown", "no branch summary"
    elif summary["branches"]["count"] and not conditions:
        detail, reason = "unknown", "branch totals without branch records"
    raw = {key: {"count": value["count"], "covered": value["covered"]}
           for key, value in (summary or {}).items() if key in ("branches", "functions", "regions")}
    # Outcomes llvm-cov counts and the records do not carry: merged or dropped conditions.
    unmatched = max(0, raw.get("branches", {}).get("count", 0) - 2 * len(conditions))
    return {"detail": detail, "reason": reason, "test_file": source.test_file,
            "source_sha256": source.sha256, "raw": raw, "functions": functions,
            "closures": closures, "unmatched": unmatched, "conditions": conditions}


def inventory_report(ledger):
    totals = ledger["totals"]
    md = ["# Branch inventory", "", f"Folder: {ledger['folder']}. Revision: {ledger['revision'] or 'unknown'}.",
          f"Invocation: {ledger['invocation'] or 'unknown'}", ""]
    md += [f"- {name}: {totals[name]['hit']}/{totals[name]['sides']} branch outcomes"
           for name in ("raw", "production", "test")]
    md += ["", "## Unknown files", ""]
    md += [f"- {p}: {e['reason']}" for p, e in ledger["files"].items() if e["detail"] == "unknown"]
    md += ["", "## Missed production outcomes", ""]
    for path, entry in ledger["files"].items():
        for c in entry["conditions"]:
            missed = [side for side in SIDES if not c[side] and not c["test"]]
            if missed:
                md.append(f"- {path}:{c['span'][0]}:{c['span'][1]} {c['function']} `{c['condition']}` "
                          f"#{c['ordinal']}: never {' or '.join(missed)}")
    md += ["", "## Production functions not shown to run", ""]
    md += [f"- {p}:{f['line']} {f['name']}: {'never executed' if f['executed'] is False else 'unknown'}"
           for p, e in ledger["files"].items() for f in e["functions"]
           if not f["test"] and f["executed"] is not True]
    md += [f"- {p}:{c['at'][0]} closure in {c['function']}: never executed"
           for p, e in ledger["files"].items() for c in e["closures"] if not c["executed"]]
    md += ["", "## Files with outcomes beyond the records", ""]
    md += [f"- {p}: {e['unmatched']}" for p, e in ledger["files"].items() if e["unmatched"]]
    md += ["", "## Profile warnings", ""] + [f"- {line}" for line in ledger["warnings"]]
    md += ["", "## Skipped tests", ""] + [f"- {line}" for line in ledger["skips"]]
    return "\n".join(md) + "\n"


def branch_inventory(args):
    folder = rel(os.path.abspath(args.source)).rstrip("/")
    sources = read_sources(args.source)
    version, summaries, branches, records = read_export(args.export, sources)
    log = read_logs(args.log)
    profiles = None
    if args.profiles:
        profiles, stale = profile_inventory(args.profiles, list(sources))
        log["warnings"] += stale
    toolchain = ""
    if args.toolchain:
        with open(args.toolchain, encoding="utf-8", errors="replace") as f:
            toolchain = f.read().strip()
    files = {path: file_entry(path, source, summaries.get(path), branches, records[path])
             for path, source in sorted(sources.items())}
    ledger = {"format": "pleochroma-branch-inventory", "folder": folder, "tool": version,
              "invocation": args.invocation, "revision": args.revision, "toolchain": toolchain,
              "profiles": profiles, **log, "files": files, "totals": ledger_totals(files)}
    owned, problems = assign_gaps(files, folder, args.owners) if args.owners else ([], [])
    for name in ("passed", "ignored"):
        expected = getattr(args, f"expect_{name}")
        if expected is not None and log["counts"][name] != expected:
            problems.append(f"{log['counts'][name]} tests {name}, expected {expected}")
    with open(args.out, "w", encoding="utf-8") as f:
        json.dump(ledger, f, indent=1)
    if args.report:
        with open(args.report, "w", encoding="utf-8") as f:
            f.write(inventory_report(ledger))
            if owned:
                f.write("\n## Gaps by step\n\n" + "\n".join(owned) + "\n")
    if args.rows:
        problems += reconcile_rows(files, folder, args.rows)
    totals, counts = ledger["totals"], log["counts"]
    print("; ".join(f"{name} {totals[name]['hit']}/{totals[name]['sides']}"
                    for name in ("raw", "production", "test"))
          + f"; unknown files {totals['unknown_files']}; tests {counts['passed']} passed, "
          f"{counts['ignored']} ignored; skips {len(log['skips'])}; warnings {len(log['warnings'])}")
    for problem in problems + log["warnings"]:
        print(f"FAIL {problem}")
    return 1 if problems or log["warnings"] else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawTextHelpFormatter)
    sub = parser.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("gaps")
    g.add_argument("--lcov", required=True)
    g.add_argument("--out", required=True)
    g.add_argument("--json-out", required=True)
    g.add_argument("--top", type=int, default=60)
    g.add_argument("--since-days", type=int, default=180)
    w = sub.add_parser("wgsl")
    w.add_argument("--out")
    r = sub.add_parser("ratchet")
    r.add_argument("--summary", required=True)
    r.add_argument("--baseline", required=True)
    r.add_argument("--update", action="store_true")
    r.add_argument("--tolerance", type=float, default=0.1)
    i = sub.add_parser("branch-inventory")
    i.add_argument("--export", required=True)
    i.add_argument("--source", required=True)
    i.add_argument("--log", required=True, nargs="+")
    i.add_argument("--out", required=True)
    i.add_argument("--report")
    i.add_argument("--rows")
    i.add_argument("--owners")
    i.add_argument("--profiles")
    i.add_argument("--toolchain")
    i.add_argument("--expect-passed", type=int)
    i.add_argument("--expect-ignored", type=int)
    i.add_argument("--invocation", default="")
    i.add_argument("--revision", default="")
    c = sub.add_parser("branch-compare")
    c.add_argument("--before", required=True)
    c.add_argument("--after", required=True)
    c.add_argument("--justify")
    args = parser.parse_args()
    if args.cmd == "gaps":
        gaps(args)
    elif args.cmd == "wgsl":
        wgsl(args)
    elif args.cmd == "ratchet":
        sys.exit(ratchet(args))
    else:
        try:
            sys.exit(branch_inventory(args) if args.cmd == "branch-inventory" else branch_compare(args))
        except (OSError, ValueError, KeyError, IndexError) as error:
            print(f"{args.cmd}: {error!r}", file=sys.stderr)
            sys.exit(2)


if __name__ == "__main__":
    main()
