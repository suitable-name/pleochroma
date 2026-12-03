# Corundum growth chemistry: the Fermi-level model (data_version 7, 2026-11-27)

The corundum host of `crates/pleochroma/data/chromophores.toml` carries a `[host.fermi]` block. A
color recipe with growth chemistry (`ColorRecipe.fermi`) takes every dopant's charge state from
the Fermi level instead of the fixed `valence_split`. Code:
`crates/pleochroma/src/optics/chromophore/fermi/`. Band rows:
`scripts/chromophores/estimate_bands.py` (prints the TOML rows, reproducible). Plan and decisions:
`C:/temp/mcp2/plan_sapphire_dopants_2026-11-27.md`.

## 1. The model

- Energies in eV above the valence-band maximum; band gap 9.31 eV (Dorenbos 2025: VB top -9.57 eV,
  CB bottom -0.26 eV on the vacuum scale).
- Each dopant on the Al site has species with an effective charge relative to Al3+ and a
  charge-transition level between neighbouring species. At Fermi level E_F and the freeze-in
  temperature T, `f(q+1)/f(q) = exp((level - E_F)/kT)`.
- Native defects V_O (0, +1, +2) and V_Al (-3 ... 0) with formation energies linear in E_F and in
  the oxygen potential `Δμ_O(T, pO2)` (V_O: +Δμ_O, V_Al: -3/2 Δμ_O).
- Charge neutrality of dopants, native defects and free carriers sets E_F (bisection in the gap).
  Or the user fixes E_F; the model then reports the co-dopant amount (Mg, Be lower it; Si, Ge
  raise it) that reaches that level, or that none does.
- Freeze-in temperature: melt growth 2300 K, flux 1500 K, or the last anneal treatment with Fermi
  conditions (reducing 1400 °C H2, oxidizing 1600 °C O2, beryllium diffusion 1790 °C O2).
- Trapped holes: GIA's h•-Cr3+ and h•-Fe3+ pairs are the species Cr4+ and Fe4+ of the model (the
  hole sits on oxygen next to the ion; Dorenbos 2025 marks these computed TM4+ states "Bader"
  states). Holes go to the highest level first, Cr (2.47 eV) before Fe (1.97 eV), as GIA states.
- The pair Fe2+-Ti4+ needs no compensator in this mode: charge neutrality already balances Mg
  against Ti.
- Fe3+ carries `growth_chemistry_scale = 0.15`. Its bands were fitted with Fe3+ = 0.15 of the iron
  (the fixed `valence_split` of that fit), while the fitted sapphires hold nearly all of their iron
  as Fe3+, as this model gives it. The coefficients therefore stand for 0.15 of the iron, and the
  resolver multiplies the Fe3+ amount by 0.15 in this mode. Rows fitted per real ion (the GIA
  cross-sections of Cr3+, V3+ and the pairs, and every row of data_version 7) need no factor.

## 2. Levels (eV above the VBM)

| Element | Levels | Tier | Source |
|---|---|---|---|
| Ti | 3+/2+ 7.0; 4+/3+ 4.75 | measured | Dorenbos 2025 Figs. 26/27 (4+/3+: 4.9 charge transfer, 4.6 photo-ionization) |
| V | 5.75; 3.76 | measured | Dorenbos 2025 |
| Cr | 6.92; 4+/3+ 2.47 | measured; derived | Dorenbos 2025 (reconstructed curve for 4+/3+) |
| Mn | 4.7; 4.0 | measured | Dorenbos 2025 (4.7 +-0.2 estimate from McClure's onset) |
| Fe | 4.6; 1.97 | measured; derived | Dorenbos 2025 |
| Co | 3.72; 1.82 | measured; derived | Dorenbos 2025 |
| Ni | 3.1; 0.52 | measured; derived | Dorenbos 2025 (3.1 eV is GIA 2023's 400 nm band); Chen & Kröger 1985: thermal 2.46 eV |
| Cu | 3+/2+ 4.27 | derived | Dorenbos 2025 reconstructed curve |
| Mo, Ru, Pd | Mo 6.82, 5.59; Ru 6.34, 4.25; Pd 4.75, 3.96 | estimated | 3d trend: level = a - b I_q against NIST ionization energies (3+/2+: 16.49 - 0.3565 I_3, rms 0.83 eV; 4+/3+: 17.19 - 0.2874 I_4, rms 0.77 eV) |
| Mg, Be | 0/-1 0.5 | estimated | shallow in the Futazuka 2020 energies (Chen et al. 2022 Fig. 1), below the TM hole levels |
| Si, Ge | +/0 8.8, 8.6 | estimated | donors below the conduction band (no corundum value found) |

Native defects (Chen, Foulkes, Heuer & Finnis 2022, Phys. Rev. Materials 6, 063404, Fig. 1a,
Futazuka 2020 hybrid-DFT energies, air at 1400 °C): V_O2+ -3.5 eV at E_F = 0, neutral V_O 5.6 eV
(levels 4.4 and 4.7 eV, chosen so the two agree; the Choi et al. 2013 HSE levels 3.2 / 4.1 eV come
from another calculation); V_Al3- 15.0 eV at E_F = 0, levels 2.6, 1.7, 1.4 eV (Choi 2013 HSE).
The Al/Al2O3 limit lies 3.5 eV below air at 1400 °C in `Δμ_O`.

## 3. Checks of the model against its sources (Python twin of the code, 2026-11-27)

| Case | Model | Reference |
|---|---|---|
| undoped, air, 1400 °C | E_F 3.70 eV | Chen 2022 Table I: 3.69 eV; the grower: about 3.8 |
| undoped, reducing melt | 5.61 eV | Chen 2022: 5.80 eV at the reductive limit |
| Ni 5 ppma after 1600 °C O2 | 75 % Ni3+ | GIA 2023: the O2 anneal turns most Ni into Ni3+ (band up about 8x) |
| Co 100 ppma grown in air | 89 % Co3+ | cobalt sapphire grown in air is Co3+ and green; the measured teal crystal is section 7 |
| Ti 100 ppm grown in argon | 90 % Ti3+ | Czochralski Ti:sapphire is pink |
| Fe 1000 + Ti 100 ppm in argon | Fe2+ 10 %, Ti4+ 95 % | the blue Fe2+-Ti4+ pair forms |
| Mg 500 ppm in air (melt) | Mg above solubility | MgAl2O4 spinel (Greskovich & Brewer 2001) |

Two more cases, from the twin extended by the resolver and the body color (2026-12-01; it
reproduces the Rust body color of the first test run to 0.01 in L*a*b*):

| Case | Model | Reference |
|---|---|---|
| Fe 1000 + Ti 100 ppm in argon, 5 mm | L* 31.6, a* -1.4, b* -24.8 | the recipe on the fixed split: 29.1, -1.8, -24.4 (dE00 2.0). Without the Fe3+ factor: 23.3, -11.2, +23.4, a dark green stone |
| Ni 5 ppma with the Fermi level fixed at 3.3 eV | in air 7.7 ppma Mg reach it; in argon no amount does (3.39 eV with the largest Mg amount, 3.46 eV with Be) | without oxygen the vacancies take up the acceptors; the check then says so (C3) |

## 4. Chromophores of data_version 7

| Species | Tier | Basis |
|---|---|---|
| Cr4+ (h•-Cr3+), Fe4+ (h•-Fe3+) | measured | GIA 2020 cross-section sheet (fixture `gia_hole_cr3plus_fe3plus_sigma_5nm.csv`) |
| Ni3+ | measured | GIA 2023 Fig. 30 digitized from the PDF vector strokes (fixture `gia2023_ni3plus_sigma_5nm.csv`) |
| Ni2+, Co2+ | derived | Müller & Günthard 1966 (Δ, B), Tanabe-Sugano, d-d anchor; Co2+ also the band near 600 nm of the GIA 2020 bicolor crystal, its strength fitted to that crystal's two colors (section 7) |
| Co3+ | derived | bands near 440/645 nm (Zhu et al. 2024; GIA 2020 GemNews) + charge transfer at its level, with the width of the measured Ni3+ band (section 7) |
| Mn4+ | derived | Khomenko et al. 2022 (Dq 1898, Dq/B 2.77) + charge transfer |
| Cu3+ | derived | Blumberg et al. 1963 positions + charge transfer |
| Mn3+, V2+, V4+, Mo3+, [Mg]0, [Be]0 | transferred | isoelectronic / other-host scaling (see the script) |
| Ru2+, Pd2+ | described | no spectrum anywhere; placed on a lab grower's color words, weak |

Anchors (per ion): spin-allowed d-d 1.0e-19 cm² (GIA: V3+ 1.0e-19, Cr3+ 1.6e-19), d1 5e-20, 4d d-d
3e-19, oxygen-to-metal charge transfer 2.0e-17 cm² with FWHM 0.7 eV at the charge-transition level
(GIA 2023 Ni3+ 2.1e-17; Tippins 1970 widths). The Co3+ band has 0.50 eV (section 7).

## 5. Crystal check

C1 solubility (Mg: Greskovich & Brewer 2001; Ni: Elrefaie & Smeltzer 1981; Fe solvus) fails;
C2 native vacancies above 300 ppma fail, above 100 are a risk (GIA 2017: the pairing rules break down
above a few hundred ppma); C3 an unreachable fixed Fermi level fails; C4 metal precipitation (Cu,
Ni, Mo, Ru, Pd under reduction), C5 volatility (Cu, Mo, Ru), C6 radius mismatch over 30 % without
solubility data, C7 Ti above 1200 ppma (bubbles, rutile silk), C8 over 500 ppma of dopants, C9
estimated levels: risks.

## 6. Known gaps

- Futazuka 2020 (Phys. Rev. Materials 4, 073602) and Choi 2013 were not read in full: the Mg, Be,
  Si, Ge levels and the native formation energies are read from Chen 2022's figure or estimated.
- No measured absorption for Mn, Cu, Mo, Ru, Pd, V2+, V4+ in corundum; no lattice Co2+ is certain.
- Fe3+ broadens and strengthens above 700 ppma (GIA 2023); the model keeps it linear.
- The Fe2+-Fe3+ pair keeps its product law on the real shares. Its constant was fitted with
  Fe2+ = 0.85 and Fe3+ = 0.15 of the iron; in this mode Fe2+ is the few percent the donors and
  the atmosphere leave, so the 800 nm band of a stone with iron alone comes out weaker than on the
  fixed split. The Fe2+ share of the fitted stones is not known, so no factor is set for the pair.
- Photochromism (tenebrescence) is a light-driven state change the model does not show.
- The grower's own Fermi energy plots are not available; their charge states for Mo, Ru and Pd
  cannot be compared.
- No hydrogen: crystals grown in water (hydrothermal) balance Ni2+ and Co2+ with hydrogen and are
  outside the model (section 7).

## 7. Check against stones the model was not built from (2026-12-01)

Twelve stones from two papers, with the species set by hand as the authors report them (Python
twin; `holdout_tairus.py` and `holdout_more.py` in `C:/temp/mcp2/sapphire_fermi_2026-11-27/scripts`):

- Thomas, Mashkovtsev, Smirnov & Maltsev, Gems & Gemology, Fall 1997: hydrothermal sapphires
  with Ni2+, Ni3+ and Cr3+ (microprobe wt.%, oxygen buffer, color).
- Stone-Sundberg, Sun, Ahline & Renfro, Gems & Gemology, Spring 2020 (GemNews): a bicolor
  flame-fusion sapphire, teal end Co 140 and Cr 4 ppma, purple end Co 120 and Cr 470 ppma.

| Stones | Seen | Model, before the cobalt re-fit | |
|---|---|---|---|
| Cr3+ 0.07 wt% | pink | pink | hit |
| Cr3+ with a little Ni2+ | light reddish purple | light purple | hit |
| Cr3+ with Ni3+ below 0.01 wt% | pinkish orange | pinkish orange at about 2 ppma Ni3+ | hit, the amount is not measured |
| Ni3+ | yellow | yellow up to about 10 ppma, nearly black at 55 | hue right |
| V3+, daylight and 2856 K | the known change to purple | grayish blue-green to grayish violet | hit |
| Ni2+ 0.23 to 0.34 wt% NiO, with and without Cr | greenish blue | violet-blue | miss |
| Ni2+ with Ni3+ | green, blue-green | grayish green | partly |
| Co 140 ppma | teal blue | bright green | miss |
| Co 120 with Cr 470 ppma | purple | dusty rose | miss |

Every hit rests on measured spectra, every miss on a derived one; where the single ions were
right, their sum was right. The nickel stones are grown in water at 600 °C, where hydrogen
balances Ni2+: the model's own growth conditions cannot make them, and their Ni2+ bands (377,
599 and 970 nm) sit apart from those of the hydrogen-annealed melt crystals the Ni2+ row comes
from (342, 574 and 935 nm). The Ni2+ row is left as it is.

**Cobalt, re-fitted.** The flame-fusion crystal lies inside the model, so its miss was the
model's. No spectrum of it is published: only the bands (Co3+ 440 and 640 nm, Co2+ near 600 nm),
the amounts and the two colors. Two changes make both ends come out when the crystal is grown
from the melt in a neutral atmosphere (Fermi level 3.73 eV, half the cobalt Co2+):

- the Co3+ charge-transfer band keeps its place (3.72 eV) and its strength, but has the width of
  the one measured charge-transfer band of a trivalent ion here, Ni3+ (0.50 eV, GIA 2023), not
  the generic 0.7 eV. With the wide band its tail took the blue, and no strength of the 600 nm
  band gave teal and purple together;
- Co2+ carries a band at 600 nm of 3.0e-19 cm² beside its two Tanabe-Sugano bands.

At the swatch path (9.9 mm) the teal end reads L* 61.6, C* 68.9, h 188, and the purple end
L* 13.0, C* 27.5, h 325 (a dark purple; L* 47.6, h 319 at 4 mm). In air nine tenths of the cobalt
are Co3+ and the stone is green (h 160); reduced it is Co2+ and turquoise blue (h 211). The fit
rests on one crystal and two color words, so both rows stay "derived".
