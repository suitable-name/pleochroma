//! CIE D65 relative spectral power in 10 nm steps.
//!
//! The runtime uses these tables, and the build crate reads this file for the WGSL layout.

/// CIE Standard Illuminant D65, 380-780 nm at 10 nm intervals (41 values), CIE 15:2004 Table T.3.
pub const CIE_D65_SPD_380_780_10NM: [f32; 41] = [
    49.9755, 54.6482, 82.7549, 91.4860, 93.4318, 86.6823, 104.865, 117.008, 117.812, 114.861,
    115.923, 108.811, 109.354, 107.802, 104.790, 107.689, 104.405, 104.046, 100.000, 96.3342,
    95.7880, 88.6856, 90.0062, 89.5991, 87.6987, 83.2886, 83.6992, 80.0268, 80.2146, 82.2778,
    78.2842, 69.7213, 71.6091, 74.3496, 61.6045, 69.8856, 75.0870, 63.5928, 46.4182, 66.8054,
    63.3828,
];

/// CIE D65, 300-380 nm at 10 nm intervals, CIE 15:2004 Table T.3.
/// Its last value is the first entry of [`CIE_D65_SPD_380_780_10NM`].
pub const CIE_D65_SPD_300_380_10NM: [f32; 9] = [
    0.0341, 3.2945, 20.236, 37.0535, 39.9488, 44.9117, 46.6383, 52.0891, 49.9755,
];
