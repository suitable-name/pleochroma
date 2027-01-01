# Evidence ledgers

A ledger is a test target that holds every scenario of one source board against a test that
can run. A clean source audit is **not** a pass: only run records can show one, and a `gap`
is never a pass. The machine is `pleochroma_rules::evidence`; its defect tests are beside it.

## Files of a ledger

| File | Content | Written by |
| --- | --- | --- |
| `hierarchy.tsv` | group, one TAB, then its leaf ids separated by spaces | reviewer |
| `inventory/*.tsv` | one row for each scenario, read from the leaf texts | reviewer |
| `demands.tsv` (optional) | what a scenario's record and run must show beyond the usual | reviewer |
| `records/*.tsv` | the mapping, one file for each mapping group | mapping lanes |
| `example.tsv` | one worked record that passes | reviewer |
| `runs/*.txt`, `reached.tsv` | run records for sign-off | lead |

A mapping lane edits only its own file in `records/`. It never edits the inventory to make a
record fit; a wrong or missing scenario is reported to the lead.

An inventory row has six columns separated by one TAB: leaf, group, label (the finding),
scenario key (kebab case), class (`required`, `superseded`, `unconfirmed`, `owner`) and the
behavior in words.

## Records

One line for each scenario of the inventory, thirteen columns separated by one TAB, no header,
no comments, no blank lines, UTF-8. Name the file after the group. No column is empty; `-`
marks a column that the status has nothing to name for.

| # | Column | What to write |
| --- | --- | --- |
| 1 | leaf | source leaf id, as in the inventory |
| 2 | scenario | scenario key, as in the inventory |
| 3 | package | cargo package of the test |
| 4 | target | `lib`, `bin:NAME`, `test:NAME` or `example:NAME` |
| 5 | features | `default`, `none`, or the list after `--no-default-features`; `default,extra` adds to the default set; a target's `required-features` must be in it |
| 6 | test | full path as `cargo test -- --list` prints it; for a target with its own `main` the name the check is registered under |
| 7 | production | `path/from/workspace/root.rs::item` or `::Type::method`; outside `.rs` a text that stands in the file |
| 8 | assertion | the source of the assertions that catch the regression, separated by ` ;; ` |
| 9 | input | the concrete input |
| 10 | expected | the expected value and why it is independent of the code under test |
| 11 | control | `test:PATH` of a passing control in the same target, or `same:` and the passing assertion |
| 12 | regression | the change that makes the test fail; for `superseded` what replaced the obligation |
| 13 | status | see below |

An assertion snippet is compared token by token, so wrapping and trailing commas do not
matter; it has to hold an `assert`, `panic`, `expect`, `unwrap_err` or `Err`. For an assertion
in a helper write `helper=>snippet` (same file) or `path/from/root.rs::helper=>snippet`; the
helper is a function declared directly in that file (not a method), and the test body has to
name it.

| Status | Meaning | Columns that may be `-` |
| --- | --- | --- |
| `reviewed` | read in source; the test is registered, compiled on Linux, not ignored | none |
| `external` | needs a platform or an owner run | all but input, expected, regression |
| `superseded` | only for scenarios of the class `superseded`, and required for them | all but regression |
| `gap` | no sufficient evidence; say what would close it | all but input, expected, regression |

A scenario of the class `owner` is `external` or `gap`. A ledger may ask a `superseded` record
to name its replacement in the control column: `record:LEAF/KEY` or `board:ID`.

The audit refuses a `return` before the first assertion (other than `return Err`). A test that
skips without a fixture or adapter is `external`. The one exception is a guard that a ledger
rules out (`Sources::rule_out_skip`) because it asserts the guard's condition itself.

## Run records

The sign-off test of a ledger is ignored until the run files exist. Each file of `runs/`
starts with these lines, followed by the unchanged output of one target in one feature set:

```text
# package=NAME
# target=lib
# features=default
# kind=list        (output of `-- --list`) or run
# flags=--show-output   (run files only; `uiprobe` for a window harness)
```

`--show-output` is required: without it a skip line of a passing test is not seen.

`reached.tsv` has seven TAB columns: leaf, scenario, package, target, features, kind,
observation.

| Kind | Observation | Shows |
| --- | --- | --- |
| `coverage` | `path:line hits=N` of an assertion line, from a coverage run | the assertion ran |
| `fault` | the line of the run under the regression, with the test path and `FAILED` | the test detects it |
| others | a `RunKind` the ledger passes in, for scenarios whose demand names it | see the ledger |

Every reviewed scenario needs `coverage` or `fault`.

## Limits

The audit reads source text: it follows ordinary `mod` declarations, `cfg` and `cfg_attr` for
a Linux host, and does not expand macros. It checks that a production symbol is declared, not
that the test calls it; the reviewer reads that.
