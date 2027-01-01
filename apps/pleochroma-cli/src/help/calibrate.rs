//! The help page of `calibrate-precision`, which the command list leaves out.

pub(super) const CALIBRATE_PRECISION: &str = "\
Usage: pleochroma-cli calibrate-precision LIBRARY --out PATH [--limit N]

Compares every figure of every design of the design library LIBRARY with the same figure on the
grid shifted by half a cell, as metrics --precision does for one design file: the grids 24 and
48, the lights standard, tent and sun, the tilt means to 90 and to 30 degrees under the
standard, and the pattern figures with the dark pocket and the region lightness. LIBRARY is
opened read-only.

--out PATH gets a CSV table, one line per comparison, the designs in ascending entry id. A
design that cannot be measured gets one line that says why. PATH must not exist, and it appears
only when the run is complete: until then the lines are in PATH.<number>.partial beside it.
Standard error holds one progress line per design and the counts of the run.

  --limit N   Only the first N designs by entry id, for a trial run.

The run is long.

Exit codes: 0 success, 1 a wrong command line, 2 no design could be measured, 3 a file that
cannot be read or written.
";
