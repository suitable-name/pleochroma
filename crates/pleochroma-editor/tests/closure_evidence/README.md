# Editor closure evidence

This audit checks that the carried findings have records and that cited tests
can be located in the editor sources. A clean audit can still list open gaps.
**A gap is never a pass.** Only a separate test run can establish runtime results.

## Maintaining the ledger

1. Keep `inventory.txt` independent of the records. Take the direct children of
   each priority group of the source board, in its order. Keep one lowercase 16-digit hex key per line. Exclude archived work
   and test subtasks. The original snapshot has 520 findings in 85 groups
   across 25 areas.
2. Read the finding, production path and regression together. Add one row per
   finding and test relationship to `records/*.tsv`. Use eight tab-separated
   fields without a header, in this order.

   | Field | What to record |
   | --- | --- |
   | Finding | Inventory key |
   | Report | Report identifier and any related labels |
   | Production | Crate-relative `path::symbol` |
   | Test | Crate-relative `path.rs::test_function` |
   | Input | Concrete setup or action that exposes the defect |
   | Expected | Result derived independently of the implementation |
   | Regression | What incorrect behavior the test catches, or what remains unproven |
   | Status | One of the five values below |

   Use `reviewed` for evidence inspected in source and `fixture` for a test
   that depends on a fixture whose availability must be confirmed. Use
   `external` for a prerequisite outside the editor and `gap` for missing or
   insufficient evidence, and `history` when only a listing taken before a test
   moved could close it. For each of the last three, use `-` for an unavailable
   production or test reference. State the reason and what would close it.

   `closure.rs` pins the number of open rows of each status, so a row cannot be
   dropped or closed without changing that table.
3. For the four controls in `cases.rs`, maintain `links.tsv` separately from
   the records. Each row gives the category, space-separated report IDs and
   space-separated finding keys. Pair them by position. Each test in that
   category needs reviewed rows for every pair. When changing a control, retain
   a mutation that fails if the defect returns.
4. When authorized, run the audit and the cited tests. Compare executed names
   and counts with the records and report ignored or skipped cases separately.

## Limits of the audit

Production references identify a file and a symbol for manual inspection.
The audit checks file existence. Reviewers verify the named symbol.
Test registration is a heuristic based on ordinary module declarations,
attributes and function names. It cannot fully resolve macros, build settings
or conditional compilation. The four controls additionally check selected
source tokens in order. Static references and token matches cannot prove that
a branch ran, a fixture loaded or an assertion detected the defect.
