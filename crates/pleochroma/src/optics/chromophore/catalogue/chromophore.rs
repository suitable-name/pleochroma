//! Chromophore, absorption band and luminescence data of the chromophore catalogue, with their
//! validation.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{
    CompensatorData, EDGE_DEFAULT_FWHM_CM1, HostData, KINDS, PAIRING_LINEAR_FIRST_PARTNER,
    species_element, unit_is_valid,
};

/// Calibration basis for a pair that uses a specific sublattice rather than all cation sites.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairCalibration {
    /// Number of eligible sites per host formula unit.
    pub sites_per_fu: f64,
    /// Largest supported combined donor and acceptor fraction of those sites.
    pub max_occupancy: f64,
    /// Citation supporting the separate site, its occupancy, and the band calibration.
    pub source: String,
}

/// Definition of an absorbing chromophore in a host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChromophoreData {
    /// Stable identifier (e.g. `"Cr3+"`, `"Fe2+-Ti4+"`).
    pub id: String,
    /// Classification: `"ion"`, `"ivct_pair"`, `"end_member"`, `"color_centre"`, `"colloid"` or
    /// `"intrinsic"` (host matrix, always on).
    pub kind: String,
    /// Elements that constitute or drive this chromophore.
    pub elements: Vec<String>,
    /// Coordination / site description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// Number of sites of the sublattice named by [`Self::site`] per host formula unit (2 for the
    /// octahedral Al sites of YAG), where the data states it. It documents the sublattice; the
    /// concentration basis is `conc_unit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sites_per_fu: Option<f64>,
    /// Explicit concentration unit (e.g. `"wt_pct_oxide:Cr2O3"`, `"ppm_site"`).
    pub conc_unit: String,
    /// Typical concentration range `[min, max]` in `conc_unit`: the amount of the chromophore's
    /// driving element(s) as an analysis reports it (the element total; for a chromophore with
    /// several elements the total of all of them together; a valence species receives the share
    /// the host's split, after treatments, assigns to it), for the stones whose color the
    /// chromophore causes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conc_typical: Option<[f64; 2]>,
    /// Maximum plausible concentration in `conc_unit`, with the same meaning as `conc_typical`.
    /// It bounds a recipe: an element may not exceed the largest `conc_max` of the chromophores it
    /// can feed under the recipe's treatments ([`HostData::element_conc_max_split`]), and the
    /// elements of a multi-element chromophore may not add up to more than its `conc_max`
    /// ([`HostData::cap_summed_amounts`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conc_max: Option<f64>,
    /// Species label (`"Fe3+"`) of the single element this chromophore represents; selects the
    /// fraction from the host's `valence_split`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valence: Option<String>,
    /// Growth chemistry only: the factor on the amount of this species when the charge states
    /// come from the Fermi level (`None`: 1).
    ///
    /// Bands fitted under the fixed `valence_split` stand for the share that split gives the
    /// species. Where the fitted stones hold another share of the element as this species, the
    /// coefficients are off by the ratio of the two per real ion. The fixed split hides that
    /// (it is the split of the fit); the Fermi model gives the real share, so its amount is
    /// multiplied by this factor: the split's share over the real share of the fitted stones
    /// (above 0, at most 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub growth_chemistry_scale: Option<f64>,
    /// `ivct_pair`: the two partner species (`["Fe2+", "Ti4+"]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partners: Vec<String>,
    /// `ivct_pair` with `random` pairing: number of qualifying neighbour sites z.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_z: Option<f64>,
    /// Optional site basis and valid occupancy range of the calibrated pairing model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pair_calibration: Option<PairCalibration>,
    /// `end_member`: id of the host end member that supplies the mole fraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_member: Option<String>,
    /// Pairing law for IVCT pairs, selectable per pair in the data: `"clustered_min"` (alias
    /// `"clustered"`): `c_pair = min(c_A, c_B)`, linear in the scarcer partner; `"product"`
    /// (alias `"random"`): `c_pair = pair_z * c_A * c_B * 1e-6` in `ppm_site`;
    /// `"linear_first_partner"`: `c_pair = c_A`, linear in the first partner, the second being a
    /// constituent of the host formula that is always present (it is not an input of the recipe).
    /// With a `compensator` the compensated partner enters as `max(0, partner - compensator)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing: Option<String>,
    /// Confidence of pairing law.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairing_confidence: Option<String>,
    /// Empirical quadratic coefficient for reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_coeff_empirical_per_ppm2: Option<f64>,
    /// `ivct_pair`: an element that binds one partner into an inactive complex (corundum Mg
    /// binds Ti4+ into inactive Mg-Ti). Data-driven, never hard-coded in the resolver.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compensator: Option<CompensatorData>,
    /// Other chromophores required for this one to absorb, by exact chromophore id; an entry
    /// that is no id of the host (an element symbol, a qualified note) is documentation only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// Other chromophores that mutually exclude this one, by exact chromophore id (see
    /// [`Self::requires`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excludes: Vec<String>,
    /// Chromophores that quench this chromophore's luminescence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quenched_by: Vec<String>,
    /// Confidence level: `"measured"`, `"verified"`, `"secondary"`, `"estimate"`, or `"unknown"`.
    #[serde(default = "default_confidence")]
    pub confidence: String,
    /// Reason string if data is suspect; the whole chromophore is then hidden and skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suspect: Option<String>,
    /// Absorption bands.
    #[serde(default, rename = "band")]
    pub bands: Vec<BandData>,
    /// Luminescence / fluorescence entries.
    #[serde(
        default,
        rename = "fluorescence",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub fluorescence: Vec<FluorescenceData>,
}

fn default_confidence() -> String {
    "secondary".to_string()
}

impl ChromophoreData {
    /// The elements an `ivct_pair` needs in a recipe: both partners' elements, or the first
    /// partner's alone under the `"linear_first_partner"` law.
    #[must_use]
    pub fn pair_elements(&self) -> Vec<&str> {
        let take = if self.pairing.as_deref() == Some(PAIRING_LINEAR_FIRST_PARTNER) {
            1
        } else {
            self.partners.len()
        };
        self.partners
            .iter()
            .take(take)
            .map(|p| species_element(p))
            .collect()
    }

    /// Bands the forward model may use: not suspect, with centre, width and peak coefficient.
    pub fn usable_bands(&self) -> impl Iterator<Item = &BandData> {
        let hidden = self.suspect.is_some();
        self.bands.iter().filter(move |b| {
            !hidden && b.suspect.is_none() && b.peak_coeff.is_some() && b.fwhm_cm1.is_some()
        })
    }

    /// Whether this chromophore is offered: not suspect and at least one usable band.
    #[must_use]
    pub fn is_offered(&self) -> bool {
        self.usable_bands().next().is_some()
    }

    pub(super) fn validate_and_normalize(
        &mut self,
        host: &HostData,
        optical: &str,
    ) -> Result<(), String> {
        let hid = &host.id;
        let cid = self.id.clone();
        if !KINDS.contains(&self.kind.as_str()) {
            return Err(format!("{hid}/{cid}: unknown kind {}", self.kind));
        }
        if !unit_is_valid(&self.conc_unit) {
            return Err(format!(
                "{hid}/{cid}: unit {:?} is not in the fixed unit list",
                self.conc_unit
            ));
        }
        if let (Some(t), Some(m)) = (self.conc_typical, self.conc_max)
            && !(t[0] >= 0.0 && t[0] <= t[1] && t[1] <= m)
        {
            return Err(format!(
                "{hid}/{cid}: conc_typical must lie in [0, conc_max]"
            ));
        }
        if let Some(m) = self.conc_max
            && (!m.is_finite() || m < 0.0)
        {
            return Err(format!("{hid}/{cid}: conc_max must be finite and >= 0"));
        }
        if self
            .sites_per_fu
            .is_some_and(|n| !(n.is_finite() && n > 0.0))
        {
            return Err(format!("{hid}/{cid}: sites_per_fu must be finite and > 0"));
        }
        match self.kind.as_str() {
            "ivct_pair" => {
                if self.partners.len() != 2 {
                    return Err(format!("{hid}/{cid}: ivct_pair needs exactly two partners"));
                }
                match self.pairing.as_deref() {
                    Some("clustered" | "clustered_min" | PAIRING_LINEAR_FIRST_PARTNER) => {}
                    Some("random" | "product") => {
                        if !self.pair_z.is_some_and(|z| z.is_finite() && z > 0.0) {
                            return Err(format!(
                                "{hid}/{cid}: random/product pairing needs pair_z > 0"
                            ));
                        }
                    }
                    other => {
                        return Err(format!(
                            "{hid}/{cid}: ivct_pair needs pairing, got {other:?}"
                        ));
                    }
                }
                if let Some(comp) = &self.compensator
                    && !self.partners.iter().any(|p| p == &comp.subtract_from)
                {
                    return Err(format!(
                        "{hid}/{cid}: compensator subtract_from {:?} is not a partner",
                        comp.subtract_from
                    ));
                }
            }
            "end_member" => {
                let ok = self
                    .end_member
                    .as_ref()
                    .is_some_and(|id| host.end_members.iter().any(|m| &m.id == id && !m.colorless));
                if !ok {
                    return Err(format!(
                        "{hid}/{cid}: end_member must name a colored host end member"
                    ));
                }
                if self.conc_unit != "mol_fraction" {
                    return Err(format!("{hid}/{cid}: end_member unit must be mol_fraction"));
                }
            }
            _ => {}
        }

        let allowed_pol: &[&str] = match optical {
            "biaxial" => &["a", "b", "g"],
            _ => &["o", "e"], // uniaxial; isotropic uses only `o` but tolerates `e` in legacy rows
        };
        for band in &mut self.bands {
            band.validate_and_normalize(hid, &cid, allowed_pol, host, &self.conc_unit)?;
        }
        self.bands
            .sort_by(|a, b| a.centre_nm.total_cmp(&b.centre_nm));
        for f in &self.fluorescence {
            f.validate(hid, &cid)?;
        }
        Ok(())
    }
}

impl ChromophoreData {
    /// Runs after the host holds its chromophores again: `element_unit` reads them, so a check
    /// during the take-out loop saw none.
    pub(super) fn validate_pair_calibration(&self, host: &HostData) -> Result<(), String> {
        let needs_calibration = host
            .uncalibrated_pairs
            .iter()
            .any(|pair| self.partners.as_slice() == pair.partners.as_slice());
        let Some(calibration) = &self.pair_calibration else {
            return if needs_calibration && self.is_offered() {
                Err(format!(
                    "{}/{}: pair needs separate site calibration",
                    host.id, self.id
                ))
            } else {
                Ok(())
            };
        };
        let species_are_known = self.partners.iter().all(|species| {
            let el = species_element(species);
            host.element_unit(el).is_some()
                && host
                    .valence_split
                    .get(el)
                    .is_some_and(|split| split.contains_key(species))
        });
        if self.kind != "ivct_pair"
            || self.pairing.as_deref() == Some(PAIRING_LINEAR_FIRST_PARTNER)
            || !(0.0..=host.sites_per_fu).contains(&calibration.sites_per_fu)
            || calibration.sites_per_fu == 0.0
            || !(0.0..=1.0).contains(&calibration.max_occupancy)
            || calibration.max_occupancy == 0.0
            || calibration.source.trim().is_empty()
            || !matches!(
                self.pairing_confidence.as_deref(),
                Some("measured" | "verified" | "secondary" | "estimate")
            )
            || !species_are_known
            || !self
                .usable_bands()
                .any(|band| band.pol.values().any(|&value| value > 0.0))
        {
            return Err(format!(
                "{}/{}: invalid pair calibration or missing site-specific valence split",
                host.id, self.id
            ));
        }
        Ok(())
    }
}

/// A single absorption band; after loading always a Gaussian in energy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BandData {
    /// Band centre in nm.
    pub centre_nm: f64,
    /// Full width at half maximum in cm^-1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fwhm_cm1: Option<f64>,
    /// Band shape as written in the data: `gaussian_energy` (default), `lorentzian` or `edge`.
    /// Loading converts the last two (see [`BandData::convert_shape`]); afterwards this is
    /// `"gaussian_energy"` and [`BandData::shape_original`] records the source shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    /// Source shape when the load-time conversion changed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape_original: Option<String>,
    /// Peak absorption coefficient in cm^-1 per concentration unit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_coeff: Option<f64>,
    /// Quadratic term: the peak is `peak_coeff * c + quadratic_coeff * c^2` (cm^-1, `c` the
    /// effective concentration in the chromophore's unit), e.g. pair-enhanced corundum Fe3+.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quadratic_coeff: Option<f64>,
    /// Relative polarization weights (e.g. `{ o = 1.0, e = 0.75 }`); a missing key means weight 0
    /// for that mode (isotropic hosts: weight 1).
    #[serde(default)]
    pub pol: BTreeMap<String, f64>,
    /// Peak absorption cross section in cm^2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sigma_cm2: Option<f64>,
    /// Molar decadic absorption coefficient in L/(mol*cm).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epsilon_l_mol_cm: Option<f64>,
    /// Spectroscopic transition class.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_class: Option<String>,
    /// Band-specific confidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<String>,
    /// Reason string if band is suspect (also set by the loader's consistency checks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suspect: Option<String>,
    /// Bibliographic source citation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// CIEDE2000 residual of the fit against the fitted primary spectrum (the GIA cross-sections
    /// or the Caltech raw spectra), largest over the fitted path lengths and the D65 / A
    /// illuminants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit_residual_de00: Option<f64>,
}

impl BandData {
    /// Converts `lorentzian` and `edge` bands into the renderer's Gaussian-in-energy shape.
    ///
    /// - `lorentzian`: same centre, FWHM and peak, Gaussian wings. The integrated area is 32 %
    ///   lower than the Lorentzian's and the far wings are lost; the peak (the tabulated
    ///   quantity) is kept.
    /// - `edge`: `centre_nm` is the onset wavelength and `peak_coeff` the absorption at the onset.
    ///   The edge becomes a Gaussian whose half-maximum point on the long-wavelength side sits
    ///   at the onset: centred half a FWHM above the onset energy (a shorter wavelength) with
    ///   twice the tabulated peak, so the tail reproduces the onset value and rises towards the
    ///   UV. The width is `fwhm_cm1`, or [`EDGE_DEFAULT_FWHM_CM1`] when the band carries none.
    ///
    /// # Errors
    ///
    /// Returns an error for an unknown shape name.
    pub fn convert_shape(&mut self) -> Result<(), String> {
        match self.shape.as_deref() {
            None | Some("gaussian_energy") => {}
            Some("lorentzian") => {
                self.shape_original = Some("lorentzian".to_string());
                self.shape = Some("gaussian_energy".to_string());
            }
            Some("edge") => {
                let fwhm = self.fwhm_cm1.unwrap_or(EDGE_DEFAULT_FWHM_CM1);
                let onset_cm1 = 1e7 / self.centre_nm;
                self.centre_nm = 1e7 / 0.5f64.mul_add(fwhm, onset_cm1);
                self.fwhm_cm1 = Some(fwhm);
                self.peak_coeff = self.peak_coeff.map(|p| 2.0 * p);
                self.shape_original = Some("edge".to_string());
                self.shape = Some("gaussian_energy".to_string());
            }
            Some(other) => return Err(format!("unknown band shape {other:?}")),
        }
        Ok(())
    }

    fn validate_and_normalize(
        &mut self,
        hid: &str,
        cid: &str,
        allowed_pol: &[&str],
        host: &HostData,
        conc_unit: &str,
    ) -> Result<(), String> {
        if !self.centre_nm.is_finite() || !(250.0..=1200.0).contains(&self.centre_nm) {
            return Err(format!(
                "Band centre {} nm in {hid}/{cid} outside allowed 250-1200 nm range",
                self.centre_nm
            ));
        }
        if let Some(fwhm) = self.fwhm_cm1
            && (!fwhm.is_finite() || fwhm <= 0.0)
        {
            return Err(format!("Band FWHM {fwhm} in {hid}/{cid} must be > 0"));
        }
        if let Some(peak) = self.peak_coeff
            && (!peak.is_finite() || peak < 0.0)
        {
            return Err(format!(
                "Band peak_coeff {peak} in {hid}/{cid} must be >= 0"
            ));
        }
        if let Some(q) = self.quadratic_coeff
            && (!q.is_finite() || q < 0.0)
        {
            return Err(format!(
                "Band quadratic_coeff {q} in {hid}/{cid} must be finite and >= 0"
            ));
        }
        for (k, w) in &self.pol {
            if !allowed_pol.contains(&k.as_str()) || !(0.0..=1.0).contains(w) {
                return Err(format!(
                    "Band pol key {k:?}={w} in {hid}/{cid} invalid for the {} host (weights lie in 0 to 1)",
                    host.optical
                ));
            }
        }
        if host.optical != "isotropic" && self.pol.is_empty() {
            return Err(format!(
                "Band at {} nm in {hid}/{cid} has no pol weights",
                self.centre_nm
            ));
        }

        if let (Some(sigma), Some(peak)) = (self.sigma_cm2, self.peak_coeff) {
            let expected_alpha = sigma * host.n_site_for_unit(conc_unit);
            if expected_alpha > 0.0 && peak > 0.0 {
                let ratio = if expected_alpha > peak {
                    expected_alpha / peak
                } else {
                    peak / expected_alpha
                };
                // A note the data already carries names the author's reason; the loader marks
                // only a band without one.
                if ratio >= 1.95 && self.suspect.is_none() {
                    self.suspect = Some(format!(
                        "consistency discrepancy: peak_coeff ({peak}) does not match sigma*N_site ({expected_alpha:.4}) within 2x"
                    ));
                }
            }
        }

        // Transition class vs epsilon (ranges in L/(mol cm)).
        if let (Some(eps), Some(t_class)) =
            (self.epsilon_l_mol_cm, self.transition_class.as_deref())
        {
            let in_range = match t_class {
                "spin_allowed" => (1.0..=50.0).contains(&eps),
                "spin_forbidden" => (0.05..=2.0).contains(&eps),
                "ivct" => (100.0..=2000.0).contains(&eps),
                _ => true,
            };
            if !in_range && self.suspect.is_none() {
                self.suspect = Some(format!(
                    "consistency discrepancy: epsilon {eps} outside {t_class} bounds"
                ));
            }
        }

        self.convert_shape()
            .map_err(|e| format!("{hid}/{cid}: {e}"))
    }
}

/// Luminescence and emission parameters of one chromophore (see `resolve_fluorescence`).
///
/// A chromophore emits (gets a `FluorescentEmitter`) only when `quantum_yield` is above 0 and it
/// has at least one emission line; an entry with `uv = inert`, no lines or `quantum_yield = 0`
/// is qualitative documentation only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FluorescenceData {
    /// Peak emission wavelength(s) in nm (zero-phonon lines or band centres).
    #[serde(default, deserialize_with = "deserialize_numbers")]
    pub emission_nm: Vec<f64>,
    /// FWHM in nm of each `emission_nm` entry: one value (applies to all lines) or one per line.
    /// Required for an emitting entry. Lines narrower than the renderer's sampling limit
    /// (`MIN_EMISSION_FWHM_NM`, 1 nm) are widened to 1 nm at resolve time, keeping their area.
    #[serde(
        default,
        deserialize_with = "deserialize_numbers",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub emission_fwhm_nm: Vec<f64>,
    /// Relative weight (area share) of each `emission_nm` line: empty means equal weights,
    /// else one value per line. Normalised at resolve time.
    #[serde(
        default,
        deserialize_with = "deserialize_numbers",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub emission_weight: Vec<f64>,
    /// Optional vibronic sideband (a broad Gaussian next to the zero-phonon lines).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sideband: Option<SidebandData>,
    /// Radiative quantum yield of the isolated chromophore, `Phi_0` (0.0 to 1.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantum_yield: Option<f64>,
    /// Concentration quenching: `Phi_eff = Phi_0 * prod 1 / (1 + (c_q / c_half)^n)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quench: Vec<QuenchData>,
    /// Qualitative UV response (e.g. `{ lw = "strong", sw = "weak" }`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub uv: BTreeMap<String, String>,
    /// Confidence of the emission data (`"estimate"` when the yield, widths or the quench law are
    /// the author's estimate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<String>,
    /// Bibliographic source of the emission data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// A vibronic sideband of an emission spectrum: a Gaussian of `fwhm_nm` at `centre_nm` carrying
/// `weight` of all emitted photons (the lines share the remaining `1 - weight`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SidebandData {
    /// Sideband centre in nm.
    pub centre_nm: f64,
    /// Sideband FWHM in nm.
    pub fwhm_nm: f64,
    /// Share of the total emission in the sideband, in `[0, 1)`.
    pub weight: f64,
}

/// One quencher of a luminescent chromophore.
///
/// `c_q` is the recipe amount of the element `by`, converted from its input unit into `unit`
/// through the host's number densities, so `c_half` is stated in a convenient unit
/// (`wt_pct_oxide:FeO`) whatever unit the recipe uses for the element.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuenchData {
    /// Quenching element symbol (`"Fe"`), a selectable recipe id of the host.
    pub by: String,
    /// Concentration unit of `c_half` (any valid unit except `intensity`).
    pub unit: String,
    /// Concentration in `unit` at which the yield is halved.
    pub c_half: f64,
    /// Steepness `n` of the quench law.
    pub n: f64,
}

impl FluorescenceData {
    /// Whether this entry describes an emitter: a positive yield and at least one line.
    #[must_use]
    pub fn is_emitting(&self) -> bool {
        self.quantum_yield.is_some_and(|q| q > 0.0) && !self.emission_nm.is_empty()
    }

    fn validate(&self, hid: &str, cid: &str) -> Result<(), String> {
        let ctx = format!("{hid}/{cid} fluorescence");
        if let Some(q) = self.quantum_yield
            && !(q.is_finite() && (0.0..=1.0).contains(&q))
        {
            return Err(format!("{ctx}: quantum_yield {q} outside [0, 1]"));
        }
        let lines = self.emission_nm.len();
        if self
            .emission_nm
            .iter()
            .any(|w| !w.is_finite() || !(200.0..=2000.0).contains(w))
        {
            return Err(format!("{ctx}: emission_nm outside 200-2000 nm"));
        }
        for (name, v) in [
            ("emission_fwhm_nm", &self.emission_fwhm_nm),
            ("emission_weight", &self.emission_weight),
        ] {
            if !(v.is_empty() || v.len() == lines || (name == "emission_fwhm_nm" && v.len() == 1))
                || v.iter().any(|x| !x.is_finite() || *x < 0.0)
            {
                return Err(format!("{ctx}: {name} must be empty or one per line"));
            }
        }
        if !self.emission_weight.is_empty() && self.emission_weight.iter().sum::<f64>() <= 0.0 {
            return Err(format!("{ctx}: emission_weight must not all be zero"));
        }
        if self.emission_fwhm_nm.iter().any(|w| *w <= 0.0) {
            return Err(format!("{ctx}: emission_fwhm_nm must be > 0"));
        }
        if let Some(sb) = &self.sideband
            && !(sb.centre_nm.is_finite()
                && sb.fwhm_nm.is_finite()
                && sb.fwhm_nm > 0.0
                && (0.0..1.0).contains(&sb.weight))
        {
            return Err(format!("{ctx}: invalid sideband"));
        }
        if lines + usize::from(self.sideband.is_some()) > crate::optics::fluorescence::MAX_BANDS {
            return Err(format!("{ctx}: more than 8 emission bands"));
        }
        if self.is_emitting() && self.emission_fwhm_nm.is_empty() {
            return Err(format!("{ctx}: an emitting entry needs emission_fwhm_nm"));
        }
        for q in &self.quench {
            if q.by.is_empty()
                || !unit_is_valid(&q.unit)
                || q.unit == "intensity"
                || !(q.c_half.is_finite() && q.c_half > 0.0)
                || !(q.n.is_finite() && q.n > 0.0)
            {
                return Err(format!("{ctx}: invalid quench entry for {:?}", q.by));
            }
        }
        Ok(())
    }
}

fn deserialize_numbers<'de, D>(deserializer: D) -> Result<Vec<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Helper {
        One(f64),
        Many(Vec<f64>),
    }

    match Option::<Helper>::deserialize(deserializer)? {
        None => Ok(Vec::new()),
        Some(Helper::One(v)) => Ok(vec![v]),
        Some(Helper::Many(v)) => Ok(v),
    }
}
