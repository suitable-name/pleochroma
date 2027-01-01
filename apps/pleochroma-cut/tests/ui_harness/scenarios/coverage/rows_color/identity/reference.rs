//! Authored spectra and independently calculated sRGB reference values.

use pleochroma::{
    cast::{f32_to_u8, f64_to_f32},
    color::{body_color::Illuminant, cie1931::cie_1931_cmf},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor, BandShape},
        materials::{AbsorptionUnit, variants::VariantTensorRows},
    },
};
use pleochroma_cut_core::material::VariantChoice;
use slint::Color;

const SAVED_NAME: &str = "Harness Variant";
pub(super) const WIDTH_MM: f32 = 7.0;
// A 7 mm Girdle Width corresponds to a 9.905 mm face-up light path.
const PATH_MM: f64 = 9.905;
const BASE_BAND: [f32; 3] = [560.0, 350.0, 0.0625];
/// Allows two 8-bit levels for 5 nm quadrature and sRGB rounding.
const CHANNEL_TOLERANCE: u8 = 2;
/// The directional chips are re-fitted by the seven-band solver at the same width.
pub(super) const FIT_CHANNEL_TOLERANCE: u8 = 8;

#[derive(Clone, Copy)]
pub(super) struct Reference {
    pub(super) host: &'static str,
    pub(super) key: &'static str,
    pub(super) label: &'static str,
    /// Hand-set Gaussian bands for the ordinary and extraordinary rays, in per-mm units.
    pub(super) rays: [[f32; 3]; 2],
    /// For Tourmaline the optic axis is parallel to the table. Sapphire's is normal to it.
    pub(super) axis_in_table: bool,
}

pub(super) const BLUE: Reference = Reference {
    host: "Sapphire",
    key: "user.harness_identity_blue",
    label: SAVED_NAME,
    rays: [[620.0, 60.0, 0.125], [580.0, 70.0, 0.125]],
    axis_in_table: false,
};
pub(super) const RED: Reference = Reference {
    host: "Tourmaline",
    key: "user.harness_identity_red",
    label: SAVED_NAME,
    rays: [[460.0, 80.0, 0.125], [500.0, 85.0, 0.125]],
    axis_in_table: true,
};

impl Reference {
    pub(super) fn choice(self) -> VariantChoice {
        let band = |[center, sigma, peak]: [f32; 3]| AbsorptionBand::new(center, sigma, peak);
        let bands = |ray| vec![band(BASE_BAND), band(ray)];
        VariantChoice {
            key: self.key.to_owned(),
            label: self.label.to_owned(),
            absorption: AbsorptionTensor::uniaxial(bands(self.rays[0]), bands(self.rays[1])),
            unit: AbsorptionUnit::PerMm,
            reference_path_mm: WIDTH_MM,
        }
    }

    pub(super) fn json(self) -> String {
        serde_json::json!({
            "unit": "per_mm",
            "reference_path_mm": WIDTH_MM,
            "absorption": VariantTensorRows::from_tensor(&self.choice().absorption),
        })
        .to_string()
    }
}

/// Integrates transmission under D65 against the standard observer at 5 nm.
pub(super) fn spectrum_rgb(rays: &[&[AbsorptionBand]]) -> [u8; 3] {
    let transmission = |bands: &[AbsorptionBand], nm: f64| {
        let depth: f64 = bands
            .iter()
            .map(|band| {
                let center = f64::from(band.center_nm);
                let offset = match band.shape {
                    BandShape::GaussianWavelength => nm - center,
                    BandShape::GaussianEnergy => 1.0e7 / nm - 1.0e7 / center,
                };
                let z = offset / f64::from(band.width_nm);
                f64::from(band.peak) * (-0.5 * z * z).exp()
            })
            .sum();
        (-PATH_MM * depth).exp()
    };
    let mut xyz = [0.0; 3];
    let mut white_y = 0.0;
    for wavelength in (380_u16..=780).step_by(5) {
        let nm = f64::from(wavelength);
        let matching = cie_1931_cmf(f32::from(wavelength));
        let light = Illuminant::D65.spectral_power(nm);
        let total = rays.iter().fold(0.0, |sum, ray| sum + transmission(ray, nm));
        // Face-up in-plane color averages the light transmitted by the two polarizations.
        let throughput = if rays.len() == 2 { 0.5 * total } else { total };
        white_y = light.mul_add(f64::from(matching[1]), white_y);
        for (total, weight) in xyz.iter_mut().zip(matching) {
            *total = f64::from(weight).mul_add(throughput * light, *total);
        }
    }
    rgb_from_xyz(xyz.map(|value| value / white_y))
}

fn rgb_from_xyz([x, y, z]: [f64; 3]) -> [u8; 3] {
    let linear = [
        3.240_454_2_f64.mul_add(x, (-1.537_138_5_f64).mul_add(y, -0.498_531_4 * z)),
        (-0.969_266_f64).mul_add(x, 1.876_010_8_f64.mul_add(y, 0.041_556 * z)),
        0.055_643_4_f64.mul_add(x, (-0.204_025_9_f64).mul_add(y, 1.057_225_2 * z)),
    ];
    linear.map(|channel| {
        let value = channel.clamp(0.0, 1.0);
        let encoded = if value <= 0.003_130_8 {
            value * 12.92
        } else {
            1.055_f64.mul_add(value.powf(1.0 / 2.4), -0.055)
        };
        f32_to_u8(f64_to_f32((encoded * 255.0).round()))
    })
}

/// Converts the typed `LCh` target to sRGB without using the editor or its fitter.
pub(super) fn typed_rgb([tone, chroma, hue]: [f32; 3]) -> [u8; 3] {
    let (sin, cos) = f64::from(hue).to_radians().sin_cos();
    let a = f64::from(chroma) * cos;
    let b = f64::from(chroma) * sin;
    let y = (f64::from(tone) + 16.0) / 116.0;
    let inverse = |value: f64| {
        if value > 6.0 / 29.0 {
            value.powi(3)
        } else {
            116.0_f64.mul_add(value, -16.0) * (27.0 / 24389.0)
        }
    };
    rgb_from_xyz([
        0.950_47 * inverse(y + a / 500.0),
        inverse(y),
        1.088_83 * inverse(y - b / 200.0),
    ])
}

pub(super) fn check_rgb(at: &str, shown: Color, expected: [u8; 3]) -> Result<(), String> {
    check_channels(at, shown, expected, CHANNEL_TOLERANCE)
}

pub(super) fn check_channels(
    at: &str,
    shown: Color,
    expected: [u8; 3],
    tolerance: u8,
) -> Result<(), String> {
    let actual = [shown.red(), shown.green(), shown.blue()];
    if shown.alpha() != 255
        || actual.into_iter().zip(expected).any(|(got, wanted)| got.abs_diff(wanted) > tolerance)
    {
        return Err(format!("{at} RGB mismatch: {actual:?} instead of {expected:?}"));
    }
    Ok(())
}

/// The CIELAB hue (D65) of an sRGB swatch in degrees, 0 to 360, by the standard formulas.
pub(super) fn hue_of(color: Color) -> f64 {
    let linear = |channel: u8| {
        let value = f64::from(channel) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    let (red, green, blue) = (
        linear(color.red()),
        linear(color.green()),
        linear(color.blue()),
    );
    let relative = [
        0.4124_f64.mul_add(red, 0.3576_f64.mul_add(green, 0.1805 * blue)) / 0.95047,
        0.2126_f64.mul_add(red, 0.7152_f64.mul_add(green, 0.0722 * blue)),
        0.0193_f64.mul_add(red, 0.1192_f64.mul_add(green, 0.9505 * blue)) / 1.08883,
    ];
    let parts = relative.map(|value| {
        if value > 216.0 / 24389.0 {
            value.cbrt()
        } else {
            (24389.0_f64 / 27.0).mul_add(value, 16.0) / 116.0
        }
    });
    let redness = 500.0 * (parts[0] - parts[1]);
    let yellowness = 200.0 * (parts[1] - parts[2]);
    yellowness.atan2(redness).to_degrees().rem_euclid(360.0)
}
