"""Generate the corundum charge-state chromophore rows of chromophores.toml (data_version 7).

Run from the repository root:  python -I scripts/chromophores/estimate_bands.py > rows.toml
Needs numpy and scipy. Prints TOML `[[host.chromophore]]` blocks; paste them into the corundum
host. Every row names its tier in `confidence`:

- measured:    Gaussians fitted to a measured corundum cross-section (GIA fixtures in
               crates/pleochroma/data/reference_spectra).
- derived:     band positions from corundum crystal-field parameters (Tanabe-Sugano) or measured
               positions, strength from the anchors below.
- transferred: positions from another host or an isoelectronic ion scaled to the corundum site.
- described:   no spectrum anywhere; one or two bands placed on the hue of a grower's color word
               ("weak yellow") with the "weak" strength anchor.

Anchors (corundum, per ion): spin-allowed d-d 1.0e-19 cm^2 (GIA 2020: V3+ 1.0e-19, Cr3+ 1.6e-19),
d1 d-d 5e-20 (our Ti3+ 4e-20), 4d d-d 3e-19 (larger covalency), oxygen-to-metal charge transfer
2.0e-17 cm^2 with FWHM 0.7 eV = 5650 cm^-1 (GIA 2023: Ni3+ 2.1e-17; Tippins 1970 widths), placed
at the metal's charge-transition level above the valence band (Dorenbos 2025, Opt. Mater. 164,
117007, Figs. 26/27: the VB -> TM charge-transfer energy IS that level). "Weak" described bands:
4e-20 cm^2 (absorbance about 0.1 at 100 ppma over 5 mm).

Cobalt is fitted to a crystal (2026-12-01): the one cobalt sapphire with measured amounts and
colors, GIA 2020 GemNews (bicolor, flame fusion; teal end Co 140 and Cr 4 ppma, purple end Co 120
and Cr 470 ppma; bands at 440 and 640 nm for Co3+ and near 600 nm for Co2+; no spectrum is
published). With the generic charge-transfer width the tail of the Co3+ band took the blue, and no
strength of a 600 nm band gave both colors. So that band has the width of the one measured
charge-transfer band of a trivalent ion here (Ni3+, GIA 2023: 0.50 eV = 4033 cm^-1), and Co2+
carries a 600 nm band of 3.0e-19 cm^2: the two ends then read teal and purple when the crystal is
grown from the melt in a neutral atmosphere, where the model has half the cobalt as Co2+.
"""

import csv
import math
import pathlib

import numpy as np
from scipy.optimize import least_squares

ROOT = pathlib.Path(__file__).resolve().parents[2]
SPECTRA = ROOT / 'crates' / 'pleochroma' / 'data' / 'reference_spectra'
N_PPMA = 1.175369e17  # cm^-3 per ppma of all atoms (corundum total_atom_density x 1e-6)
DD = 1.0e-19
DD_D1 = 5.0e-20
DD_4D = 3.0e-19
CT = 2.0e-17
CT_FWHM = 5650.0
CT_FWHM_CO = 4033.0
CO2_600 = 3.0e-19
WEAK = 4.0e-20
EV_TO_CM1 = 8065.544


def fit(nm, sigma, centres_nm, lo=330.0, hi=900.0):
    """Energy Gaussians fitted to sigma(nm); returns [(centre_nm, fwhm_cm1, sigma_peak)]."""
    nm = np.asarray(nm, float)
    s = np.clip(np.asarray(sigma, float), 0, None)
    m = (nm >= lo) & (nm <= hi)
    nm, s = nm[m], s[m]
    nu = 1e7 / nm
    scale = s.max()

    def model(p):
        out = np.zeros_like(nu)
        for k in range(len(centres_nm)):
            a, c, w = p[3 * k:3 * k + 3]
            out += a * np.exp(-4 * math.log(2) * (nu - c) ** 2 / w ** 2)
        return out

    p0, lb, ub = [], [], []
    for c in centres_nm:
        p0 += [0.5, 1e7 / c, 4000.0]
        lb += [0.0, 1e7 / (c * 1.6), 800.0]
        ub += [50.0, 1e7 / (c / 1.6), 20000.0]
    wt = np.where((nm > 380) & (nm < 780), 2.0, 1.0)
    res = least_squares(lambda p: wt * (model(p) - s / scale), p0, bounds=(lb, ub), max_nfev=20000)
    p = res.x
    rms = float(np.sqrt(np.mean((model(p) - s / scale) ** 2)))
    bands = [(1e7 / p[3 * k + 1], p[3 * k + 2], p[3 * k] * scale) for k in range(len(centres_nm))]
    return sorted(bands), rms


def table(name):
    rows = [r for r in open(SPECTRA / name, encoding='utf-8') if not r.startswith('#')]
    reader = csv.DictReader(rows)
    data = list(reader)
    return {k: [float(r[k]) if r[k] else 0.0 for r in data] for k in reader.fieldnames}


def ts_d3(dq, b):
    """d3 / d8 in Oh: 4A2->4T2, 4T1(F), 4T1(P) (3A2 for d8), cm^-1."""
    root = math.sqrt(225 * b * b - 180 * b * dq + 100 * dq * dq)
    return [10 * dq, 7.5 * b + 15 * dq - 0.5 * root, 7.5 * b + 15 * dq + 0.5 * root]


def ts_d7(dq, b):
    """High-spin d7 in Oh: 4T1(F)->4T2 and 4T1(P), cm^-1 (the two-electron 4A2 is left out)."""
    root = math.sqrt(225 * b * b + 100 * dq * dq + 180 * b * dq)
    return [5 * dq - 7.5 * b + 0.5 * root, root]


def nm_of(cm1):
    return 1e7 / cm1


def band(centre_nm, fwhm, sigma, pol, cls, conf, source):
    return dict(centre_nm=centre_nm, fwhm=fwhm, sigma=sigma, pol=pol, cls=cls, conf=conf, source=source)


def ct_band(level_ev, conf, source, fwhm=CT_FWHM):
    return band(nm_of(level_ev * EV_TO_CM1), fwhm, CT, {'o': 1.0, 'e': 1.0}, 'charge_transfer', conf, source)


def dd_bands(cm1s, sigma, conf, source, fwhm=3000.0):
    out = []
    for c in cm1s:
        nm = nm_of(c)
        if 250.0 <= nm <= 1200.0:
            out.append(band(nm, fwhm, sigma, {'o': 1.0, 'e': 1.0}, 'spin_allowed', conf, source))
    return out


def measured_rows():
    rows = []
    h = table('gia_hole_cr3plus_fe3plus_sigma_5nm.csv')
    src_h = 'GIA Dubinsky 2020 cross-section sheet ({}), fitted energy Gaussians, rms {:.3f} of the peak (scripts/chromophores/estimate_bands.py)'
    for rid, species, el, cols, inits, colour in (
        ('Cr4+ (h•-Cr3+)', 'Cr4+', 'Cr', ('sigma_hCr_E_perp_c_cm2', 'sigma_hCr_E_par_c_cm2'), (360, 445, 490), 'orange'),
        ('Fe4+ (h•-Fe3+)', 'Fe4+', 'Fe', ('sigma_hFe_E_perp_c_cm2', 'sigma_hFe_E_par_c_cm2'), (331, 380, 444), 'golden yellow'),
    ):
        bands = []
        for col, pol in zip(cols, ('o', 'e')):
            fitted, rms = fit(h['lambda_nm'], h[col], inits)
            for c, w, s in fitted:
                bands.append(band(c, w, s, {pol: 1.0}, 'centre', 'measured', src_h.format(col, rms)))
        rows.append(dict(id=rid, kind='color_centre', element=el, valence=species, conf='measured',
                         typical=(1.0, 10.0), cmax=200.0, site='Hole trapped on oxygen next to the ion (an acceptor excess, Mg or Be, under oxidizing conditions)',
                         note=f'The Fermi model gives the hole to the ion when the Fermi level lies below its {species}/3+ level (Dorenbos 2025). GIA 2020: {colour}; holes go to Cr3+ before Fe3+.',
                         bands=bands))
    n = table('gia2023_ni3plus_sigma_5nm.csv')
    bands = []
    for col, pol in (('sigma_Ni3_E_perp_c_cm2', 'o'), ('sigma_Ni3_E_par_c_cm2', 'e')):
        fitted, rms = fit(n['lambda_nm'], n[col], (335, 415, 550))
        for c, w, s in fitted:
            bands.append(band(c, w, s, {pol: 1.0}, 'charge_transfer', 'measured',
                              f'GIA Emmett et al. 2023 Fig. 30 ({col}, O2-annealed, all Ni as Ni3+), digitized, fitted energy Gaussians, rms {rms:.3f} of the peak'))
    rows.append(dict(id='Ni3+', kind='ion', element='Ni', valence='Ni3+', conf='measured', typical=(1.0, 10.0), cmax=3000.0,
                     site='Octahedral Al (C3), low spin', note='O->Ni3+ charge transfer (Tippins 1970): extremely strong yellow; a few ppma color.', bands=bands))
    return rows


def estimated_rows():
    dor = 'Dorenbos 2025 Opt. Mater. 164 117007 Fig. {} (charge-transition level {} eV above the VBM = VB->metal charge-transfer energy)'
    rows = []

    def row(rid, el, species, conf, bands, note, typical=(1.0, 100.0), cmax=3000.0, kind='ion'):
        rows.append(dict(id=rid, kind=kind, element=el, valence=species, conf=conf, typical=typical, cmax=cmax,
                         site='Octahedral Al (C3)', note=note, bands=bands))

    mg = 'Mueller & Guenthard 1966, J. Chem. Phys. 44, 365 ({}: Delta {} cm-1, B {}), Tanabe-Sugano; strength from the spin-allowed d-d anchor'
    row('Ni2+', 'Ni', 'Ni2+', 'derived', dd_bands(ts_d3(1070.0, 970.0), DD, 'derived', mg.format('Ni2+', 10700, 970)),
        'Reduced nickel (Fermi level above 3.1 eV): weak d-d bands, pale.')
    co2 = ('GIA 2020 GemNews, bicolor flame-fusion sapphire (G&G 56(1)): a peak near 600 nm assigned to Co2+ '
           '(after Schmetzer & Peretti 2000, J. Gemm. 27(1)); strength fitted so that the crystal\'s two measured '
           'ends (Co 140, Cr 4 ppma: teal; Co 120, Cr 470 ppma: purple) read teal and purple when grown from the '
           'melt in a neutral atmosphere')
    row('Co2+', 'Co', 'Co2+', 'derived',
        dd_bands(ts_d7(1230.0, 915.0), DD, 'derived', mg.format('Co2+', 12300, 915))
        + [band(600.0, 3000.0, CO2_600, {'o': 1.0, 'e': 1.0}, 'spin_allowed', 'derived', co2)],
        'Co2+ (Fermi level above 3.72 eV): turquoise blue, and with Co3+ the teal of grown cobalt sapphire; '
        'GIA 2025: lattice Co2+ in corundum is uncertain.')
    co3 = 'Zhu et al. 2024 J. Lumin. (10.1016/j.jlumin.2023.120354) and GIA 2020 GemNews bicolor synthetic: bands near 440 and 645 nm'
    co3_ct = (dor.format(26, 3.72) + '; width 0.50 eV as measured for the Ni3+ charge-transfer band (GIA 2023), '
              'which the colors of the GIA 2020 cobalt crystal ask for')
    row('Co3+', 'Co', 'Co3+', 'derived',
        dd_bands([1e7 / 645.0, 1e7 / 440.0], DD, 'derived', co3) + [ct_band(3.72, 'derived', co3_ct, CT_FWHM_CO)],
        'Low-spin Co3+: green in cobalt sapphire grown in air.')
    kh = 'Khomenko et al. 2022 (PMC9863017): Dq 1898 cm-1, Dq/B 2.77 in Al2O3, Tanabe-Sugano; strength from the d3 anchor (Cr3+)'
    row('Mn4+', 'Mn', 'Mn4+', 'derived',
        dd_bands(ts_d3(1898.0, 685.0)[:2], DD, 'derived', kh) + [ct_band(4.0, 'derived', dor.format(27, 4.0))],
        'Mn4+ (Fermi level below 4.0 eV), compensated by Mg; red 678 nm emission is known.')
    bl = 'Blumberg, Eisinger & Geschwind 1963 Phys. Rev. (Cu3+ in corundum: 590, 470, 330 nm, positions only)'
    row('Cu3+', 'Cu', 'Cu3+', 'derived',
        dd_bands([1e7 / 590.0, 1e7 / 470.0, 1e7 / 330.0], DD, 'derived', bl) + [ct_band(4.27, 'derived', dor.format(26, 4.27))],
        'Cu3+ (Fermi level below 4.27 eV).')
    tr = 'transferred estimate: {}'
    row('Mn3+', 'Mn', 'Mn3+', 'transferred',
        dd_bands([17000.0, 21000.0], DD, 'transferred', tr.format('high-spin d4 Jahn-Teller pair around 10Dq 19000 cm-1 (borate Dq 1785, beryl Mn3+), d-d anchor'))
        + [ct_band(4.7, 'derived', dor.format(26, 4.7))],
        'Mn3+ is stable only between 4.0 and 4.7 eV.')
    row('V2+', 'V', 'V2+', 'transferred',
        dd_bands(ts_d3(1285.0, 575.0), DD, 'transferred', tr.format('d3 like Cr3+ with 10Dq x 0.71 (V2+/Cr3+ aqua ratio) = 12850 cm-1 and B 575 cm-1, Tanabe-Sugano')),
        'Reduced vanadium (Fermi level above 5.75 eV).')
    row('V4+', 'V', 'V4+', 'transferred',
        dd_bands([22300.0, 25300.0], DD_D1, 'transferred', tr.format('d1 like Ti3+ in corundum with 10Dq x 4/3 (Jahn-Teller pair)'))
        + [ct_band(3.76, 'derived', dor.format(27, 3.76))],
        'Oxidized vanadium (Fermi level below 3.76 eV): yellow from the charge-transfer tail.')
    row('Mo3+', 'Mo', 'Mo3+', 'transferred',
        dd_bands(ts_d3(2530.0, 400.0)[:2], DD_4D, 'transferred', tr.format('4d3: Cr3+ pattern with 10Dq x 1.4 and B 400 cm-1, 4d d-d anchor')),
        'Mo3+ needs a Fermi level between 5.6 and 6.8 eV (levels estimated from the 3d trend).')
    gw = 'described: no spectrum of {} in any oxide host was found; band placed on the hue of a lab grower\'s description (\'{}\') with the weak anchor'
    row('Ru2+', 'Ru', 'Ru2+', 'described',
        [band(430.0, 7000.0, WEAK, {'o': 1.0, 'e': 1.0}, 'unknown', 'described', gw.format('Ru2+', 'weak brown-orange')),
         band(520.0, 6000.0, 0.4 * WEAK, {'o': 1.0, 'e': 1.0}, 'unknown', 'described', gw.format('Ru2+', 'weak brown-orange'))],
        'Ru2+ needs a Fermi level above 6.3 eV (levels estimated from the 3d trend).')
    row('Pd2+', 'Pd', 'Pd2+', 'described',
        [band(400.0, 6000.0, WEAK, {'o': 1.0, 'e': 1.0}, 'unknown', 'described', gw.format('Pd2+', 'weak yellow'))],
        'Pd2+ needs a Fermi level above 4.75 eV (levels estimated from the 3d trend).')
    mgh = 'transferred estimate: [Mg]0 hole band at 2.56 eV (Al2O3:Mg, arXiv cond-mat/0012037 snippet), width 0.7 eV, strength 1/4 of the GIA hole-ion pairs'
    for el in ('Mg', 'Be'):
        row(f'[{el}]0', el, f'[{el}]0', 'transferred',
            [band(485.0, CT_FWHM, 5.0e-18, {'o': 1.0, 'e': 1.0}, 'centre', 'transferred', mgh)],
            f'A hole left on oxygen next to {el} when no Cr3+ or Fe3+ takes it (Fermi level below 0.5 eV).',
            typical=(0.1, 5.0), cmax=50.0, kind='color_centre')
    return rows


def toml(rows):
    out = []
    for r in rows:
        out.append('  [[host.chromophore]]')
        out.append(f'  id = "{r["id"]}"')
        out.append(f'  kind = "{r["kind"]}"')
        out.append(f'  elements = ["{r["element"]}"]')
        out.append(f'  site = "{r["site"]}"')
        out.append('  conc_unit = "ppma_all"')
        out.append(f'  valence = "{r["valence"]}"')
        out.append(f'  conc_typical = [{r["typical"][0]}, {r["typical"][1]}]')
        out.append(f'  conc_max = {r["cmax"]}')
        out.append('  requires = []')
        out.append('  excludes = []')
        out.append('  quenched_by = []')
        out.append(f'  confidence = "{r["conf"]}"')
        out.append(f'  # data_version 7 (Fermi model): {r["note"]}')
        for b in r['bands']:
            pol = ', '.join(f'{k} = {v}' for k, v in b['pol'].items())
            out.append('')
            out.append('    [[host.chromophore.band]]')
            out.append(f'    centre_nm = {b["centre_nm"]:.2f}')
            out.append(f'    fwhm_cm1 = {b["fwhm"]:.1f}')
            out.append('    shape = "gaussian_energy"')
            out.append(f'    peak_coeff = {b["sigma"] * N_PPMA:.6g}')
            out.append(f'    pol = {{ {pol} }}')
            out.append(f'    sigma_cm2 = {b["sigma"]:.4e}')
            out.append(f'    transition_class = "{b["cls"]}"')
            out.append(f'    confidence = "{b["conf"]}"')
            out.append(f'    source = "{b["source"]}"')
        out.append('')
    return '\n'.join(out)


if __name__ == '__main__':
    import sys

    sys.stdout.reconfigure(encoding='utf-8')
    print(toml(measured_rows() + estimated_rows()))
