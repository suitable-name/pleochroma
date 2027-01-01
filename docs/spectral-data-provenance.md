# Spectral data provenance and distribution review

This review covers 151 reference CSVs, eight data TOMLs and the crate's
embedded colorimetric inputs. Review version 1 preserves the observed
rows and the existing absorption coefficients. Sample lineage, numerical
calibration, and distribution each require their own evidence.

## D01 · Reference inventory

The reviewed checkout has 145,967 numeric rows, 26 host records, and 123
variant records. The 1 nm LED table has 401 rows and the 5 nm derivative
has 81. All 729 derivative channel values match the original samples
at the corresponding wavelengths. The publisher's independent validation
record provides all channel sums and data row 120 at 499 nm.
[CIE LED metadata](https://files.cie.co.at/Publications-datasets/CIE_illum_LEDs_1nm.csv_metadata.json)

- The [spectral inventory](../crates/pleochroma/data/provenance/spectra-v1.tsv)
  records each path, row count, endpoints, empty-cell count, columns, axis
  context, sample, units, origin and ingest record, stated notice, path
  length, and two fingerprints. Read the source comments for details such
  as digitization, baseline, detector saturation and uncertain axes.
- The [catalogue inventory](../crates/pleochroma/data/provenance/catalogues-v1.tsv)
  records file versions, stable host or variant identities and source
  fingerprints. The TOML records supply coefficient units, recipe bases,
  source citations, fit records and confidence or estimation flags.
- Both fingerprints use FNV-1a-64. Source fingerprints cover canonical
  LF UTF-8 lines including the headers, preserving the original textual
  claims. Numeric fingerprints encode a missing/present tag per cell,
  little-endian binary64 values and row boundary tags. This pins the full
  measured wavelength grid, including its deliberate sampling gaps,
  and distinguishes an empty cell from zero. The distribution evidence
  separately records the byte checksums published by CIE.

The test reader is independent of the production readers. Before updating
the inventory, review a change in observed values, headers, axes, units,
ingest details or file paths against its source record.

## D02 · Andalusite gamma traces

The retained dark- and light-zone traces each have 431 rows and numeric
fingerprint 6a1dca0c42535ced. Their headers identify distinct Taran
filenames, the gamma axis (E parallel to a), and normalization from
0.79 mm to 1.0 cm. The original filenames could not be independently
retrieved for comparison. Shared upstream lineage, normalization history,
and a possible ingest alias remain unresolved.

Retain both records and treat them as one dependent observation when
assessing evidence for new fits. The existing fitted values are historical.
A change to either fit needs the contemporaneous source files, preprocessing
history and a numerical comparison. The duplicate check distinguishes a
reviewed dependent pair from verified common-source lineage.

## D03 · Retained counts by axis

Full counts measure retained file rows. The interval is inclusive at
380 and 1300 nm. The previous local counts are recorded in the headers.
Upstream counts remain open, including the 1290 per-file value previously
cited for GRR 3570. The GRR 3570 resampling remains a separate dataset.

| Sample | E parallel c, full / interval | E perpendicular c, full / interval |
|---|---:|---:|
| GRR 226 | 133 / 133 | 93 / 88 |
| GRR 309 | 147 / 147 | 118 / 114 |
| GRR 3570 | 1300 / 1250 | 1300 / 1250 |

## D04 · Ruby and zircon interpretation

For GRR 1843 at 472.40, 474.20, and 475.99 nm, the recorded decadic
absorbances are 0.2278, 0.2147, and 0.2249. Applying T = 10^(−A) gives
0.591834, 0.609958, and 0.595799. The 474.20 nm observation is a local
transmittance maximum and an absorbance minimum.

GRR 1844 has 1,106 exact wavelength matches above 440 nm. A difference
threshold of 10^−7 absorbance units identifies 12 differences through
780 nm and another 415 beyond it. The 12 visible differences run from
440.0175 through 446.5879 nm. At 440.0175 nm the values are 0.5315318
parallel and 0.5549861 perpendicular. The maximum absolute difference in
the matched set is 0.0304836. The perpendicular measurements at 542.0862,
852.7092, and 853.3044 nm are unmatched and were excluded from the
comparison. Measurement uncertainty was unavailable, so the threshold
represents numerical resolution for this audit. Visible appearance is a
separate assessment.

## D05 · Zoisite discontinuities

| Sample and axis | Observations | Decision and uncertainty |
|---|---|---|
| GRR 3045 heated, gamma (figure E parallel to b) | 1094.5 nm, A 0.239 to 1096.3 nm, A 2.008 | Keep both near-infrared observations. The header records color-segmented digitization with about 1.84 nm and 0.012 absorbance per pixel, and estimated reading uncertainty of ±3 nm and ±0.02 absorbance. The original detector response, digitization script and reason for the terminal jump remain unverified. |
| GRR 2292 blue, beta (file E parallel to c) | 295.03 nm, A 0.4191 to 295.33 nm, A 1.2575 to 295.62 nm, A 0.3523 | Keep all three ultraviolet observations. The source record identifies the series and 3.150 mm path. Detector behavior and the cause of the spike remain unverified. |

Both neighborhoods contribute zero samples and zero direct residual terms
to the historical 380–780 nm fit. The GRR 3045 cross-check at 540 and
600 nm also lies outside the suspect neighborhood. The jumps are 1.769
absorbance and 0.8384/0.9052 absorbance respectively. The review uses
a 0.8 absorbance threshold on adjacent populated samples of these two axes
as a regression screen. A future fit that spans either neighborhood needs
separate review. [Tanzanite calibration record](chromophores/calibration-records.md)

## D06 · Yellow tourmaline baseline

GRR 1935 E parallel to c has 360 negative absorbances in 380–780 nm. Its
minimum −0.0609 at 466.69 nm would give T ≈ 1.150535 using the raw
decadic convention. The perpendicular trace has no negative observations
over the same interval. Both records retain signed data over the recorded
0.5353 cm path. Instrument offset, reflection loss and their uncertainties
remain unknown. Absolute physical calibration is unsupported.

With separate blank and interface measurements the decadic model is
A_measured = B_instrument + A_surface + a × L, where a is nonnegative
bulk decadic absorption per cm. Use T_bulk = 10^(−aL) and convert to
Napierian alpha with alpha = ln(10) × a. Report a and its residuals
per polarization. An offset or surface uncertainty of δA contributes
δA/L to the uncertainty in a at a given path. Thickness uncertainty adds
its own scale uncertainty.

The noise-free synthetic control uses an instrument offset of −0.060
absorbance, surface loss of 0.020 absorbance and paths 0.25, 0.5 and 1.0 cm.
The imposed bulk coefficients 0.10 and 0.35 per cm are recovered with
absorbance residuals below 10^−12 and differ by 0.25 per cm. These are
synthetic controls. For a second flat control, opposite ±0.0004 absorbance
perturbations yield a negative apparent slope and a zero constrained bulk
coefficient. The signed residuals retain the perturbations. The
measurements supply no basis for assigning these corrections to GRR 1935.

## D07 · Vanadium concentration denominators

The secondary source's 0.26 wt% V2O3 and quoted “305 ppma V” are retained.
In an ideal 100 g Al2O3/V2O3 mixture, 0.26 g of V2O3 and 99.74 g of Al2O3
give 1,770.19 V atoms per million cation sites or 708.08 per million total
atoms. The molar masses use V 50.9415, Al 26.9815385 and O 15.999 g/mol.
Two of every five atoms are cations in this model. Either concentration
recovers 0.26 wt% under its own denominator. Actual site occupancy, the
oxide reporting basis and the quoted 305 ppma remain unresolved.

GIA's corundum cross-section workbook independently defines its own ppma
basis as all atoms (Box A). Its workbook is separate evidence from the
secondary V-corundum table. [Corundum chromophore study](https://doi.org/10.5741/GEMS.56.1.2)

## D08 · Reduced-blue rutile

The reduced-blue variant keeps its legacy 350 nm edge at 0.8077/mm in both
polarizations. This reproduces the historical rounded target of optical depth
8 at 7 mm girdle width. The current built-in edge at the same width gives
0.64 on its separately tuned model-unit convention. The K12 path is
2.83 × width / 2.0 in mm for per-mm data. The built-in swatch uses width
divided by 7 as its model-unit path.

| Girdle width (mm) | Physical path (mm) | Legacy edge optical depth | Built-in edge optical depth |
|---:|---:|---:|---:|
| 7 | 9.905 | 8.00027 | 0.64000 |
| 10 | 14.15 | 11.42896 | 0.91429 |

The edge contribution differs by a factor of about 12.5 at either width.
No specimen trace for this reduced-blue variant is present in the cited
record. The legacy edge is an independent estimate.

## D09 · YAG concentration bases and Ce coefficient

Y3Al5O12 has 20 total atoms per formula unit, with three Y sites and five
Al sites. Two Al sites are octahedral and three are tetrahedral. The stated
Cr3+ coordination is octahedral. The historical Cr recipe assumes ppm of
all Al sites as its concentration denominator, so 3000 ppm maps to
750 ppma_all. The same number on an octahedral-only basis would be
300 ppma_all. The Ce3+ estimate assumes the three dodecahedral Y sites,
so 200 ppm maps to 30 ppma_all. The calibration evidence for the original
concentrations remains unverified. [YAG structure and Cr occupation](https://pmc.ncbi.nlm.nih.gov/articles/PMC6157326/)

The stored YAG density and formula mass imply about 9.252034 × 10^16
atoms/cm³ per ppma_all. At 460 nm, σ = 2.8 × 10^−18 cm² would give
0.259057 cm^−1 per ppma_all. The independent secondary effective value
used by the recipe is 0.186667 cm^−1 per ppma_all. At 30 ppma_all and a
5 mm path the peak depth is 3.88585 under the σN estimate or 2.800005
under the stored fit, a coefficient difference of 38.78%. The Cr and Ce
variant peak strengths follow the effective recipe coefficients on their
stated bases. Preserve these fits and the separately quoted cross section
until the primary concentration and coefficient evidence can be reconciled.

## D10 · Distribution evidence and release preflight

The [distribution graph](../crates/pleochroma/data/provenance/distribution-v1.tsv)
tracks source-only measurements and citations, embedded catalogues, LED
and CIE inputs, Rust material fits, and the generated CIE WGSL interface.
It records the disposition, evidence, reviewer and attribution requirements.
External fit citations with incomplete record-level lineage carry a hold.
The crate's MIT license covers the project-authored code and schema.

- **CIE LED** — Official CC BY-SA 4.0 permission and published checksums
  are recorded. The [CIE attribution record](../crates/pleochroma/data/provenance/cie-attribution-v1.txt)
  documents the 380–780 nm, 5 nm selection and attribution required with the
  data. [Official metadata](https://files.cie.co.at/Publications-datasets/CIE_illum_LEDs_1nm.csv_metadata.json)
- **Observer and D65** — Official CC BY-SA 4.0 evidence is recorded for
  both reference datasets at 1 nm. The historical crate inputs are a rounded
  5 nm observer table and a 10 nm D65 table over 380–780 nm. The exact upstream
  versions and conversion histories remain held for review. The WGSL
  generator emits layout and table lengths. Numerical samples reach the GPU
  through the Rust uniform and reach the CPU directly.
  [Observer metadata](https://files.cie.co.at/Publications-datasets/CIE_xyz_1931_2deg.csv_metadata.json)
  [D65 metadata](https://files.cie.co.at/Publications-datasets/CIE_std_illum_D65.csv_metadata_v2.json)
- **Caltech and GIA** — Caltech attribution and the CC BY-NC 4.0 statements
  are preserved where recorded. Contributor and distribution scope remain
  held. GIA workbook attribution is recorded and redistribution terms
  remain unresolved. The catalogue and material fits retain holds through
  their source edges.

Cargo source content excludes the local raw reference archive and the 1 nm
LED original. The complete development checkout keeps both and runs its
reference-dependent tests. Cargo's archived Cargo.toml.orig with the explicit
fixture policy enables reduced fixture mode for the extracted crate.
An intentionally reduced public source checkout can declare the same mode
with data/provenance/source-distribution.txt containing
omit-private-spectra-v1 after its distribution review. A reduced tree must
omit both groups together. It omits the private-spectrum test groups while
keeping the renderer's compiled inputs. A development tree with missing
private files fails its inventory check. Removing private files also changes
the existing diagnostic build-source fingerprint where the source walker
previously found private test includes. Products that contain unresolved
embedded data or fits remain on hold.

Before public source or binary distribution, use the D10 preflight from the
review checkout with PLEOCHROMA_PUBLIC_CONTENTS set to the staged spectral
payload manifest and PLEOCHROMA_PUBLIC_NOTICES set to the attribution text
that will accompany the payload. The manifest's first non-comment line is
source or binary, followed by one crate-relative spectral payload path or
registered generated artifact per line. The source manifest must include the
embedded inputs. A binary manifest may have no additional spectral files
because its artifact root already carries the embedded inputs.

    cargo test -p pleochroma --test distribution_provenance test_d10_distribution_gate_checks_payload_and_transitive_evidence -- --exact

Without candidate environment variables, this invocation checks the real
source and binary graph roots against the repository fixtures. Both are held
on the chromophore catalogue. The same test independently checks the
licensed LED branch with its attribution and rejects it if that notice
is stripped. The companion D10 tests exercise a synthetic approved source
package, an unreviewed output, missing evidence and a partially reduced
fixture layout. These fixtures do not create or approve a release. The
responsible owner decides whether to distribute the staged artifact.
