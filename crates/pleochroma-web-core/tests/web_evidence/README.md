# Browser evidence ledger

The target `web_evidence` holds every requirement of its source board
(groups W1 and W2, 162 leaves) against a test that can run and the assertion that detects the
regression. The files, the record columns, the statuses, the run records and the limits are
those of every ledger: `crates/pleochroma-rules/src/evidence/README.md`. Particular to this
ledger:

- Packages of the records: `pleochroma-web` (`test:page` with the features `ui-harness`,
  `lib`, `test:text_facts`), `pleochroma-web-core` (`lib`, `test:NAME`),
  `pleochroma-editor`, `pleochroma-cut-core`, `pleochroma-text`, `pleochroma-formats`,
  `pleochroma-render-jobs` and, for a desktop or phone half that is part of a leaf,
  `pleochroma-cut` (`lib`, `test:ui_harness` by scenario name) and `pleochroma-mobile-core`.
- Prefer the page test that drives the real control over a unit test of the rule; name both
  where both are needed.
- A requirement without a sufficient test is not left as a `gap`: the ledger fails on it.
  Report it to the lead, who has the test written.
- `external` is only for what a native page cannot prove: real IndexedDB, WebGL, file
  dialogs, blob URLs, the timing of a real Worker cancel, the wasm build.
- A `superseded` record names `record:LEAF/KEY` or `board:ID` in the control column.
- The guards `let Some(app) = web_app() else { return; }` and the same of `desktop_app()` in
  the browser source tests are ruled out: the ledger asserts that both apps are beside this
  crate.
- The two render job lessons are scenarios of their own, keyed by lesson id.

Record files are named after the inventory file they map (`records/w1_*.tsv`,
`records/w2_app*.tsv`, ...). `example.tsv` holds one worked record of a page test, and a test
of the target audits it against the tree.

The sign-off test is ignored until the run files exist:
`cargo test -p pleochroma-web-core --test web_evidence -- --ignored`. Beyond the headers of
every ledger, each run file of this one has two more lines, and `revision.txt` beside
`reached.tsv` names the revision under sign-off:

```text
# revision=HASH       (the commit the run was built from, as in revision.txt)
# environment=TEXT    (where it ran, for example the native page harness or a browser and its version)
```

A run of another revision or without an environment is refused. What needs a real browser and
was not run there stays `external`; the sign-off lists it.
