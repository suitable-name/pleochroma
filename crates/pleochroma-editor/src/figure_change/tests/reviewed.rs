//! P95 inputs and per-stratum rounded values transcribed from the reviewed display table.
//! The Standard grid-24 and nonstandard grid-48 controls are from the paired precision table.

use super::{Input, Scope::*};

pub(super) const ASET: &[Input] = &[
    Input::new("aset_red_pct", Rating, 3.3625, 6.8),
    Input::new("aset_green_pct", Rating, 2.5905, 5.2),
    Input::new("aset_blue_pct", Rating, 2.6687, 5.4),
    Input::new("aset_dark_derived_pct", Rating, 3.1618, 6.4),
];

pub(super) const BRILLIANCE: &[Input] = &[
    Input::new("brilliance_pct", Rating, 2.9891, 6.0),
    Input::new("brilliance_pct", Screening, 7.3889, 14.8),
    Input::new("brilliance_pct", Tent, 4.0742, 8.2),
    Input::new("brilliance_pct", Sun, 56.9301, 113.9),
];

pub(super) const CONTRAST: &[Input] = &[
    Input::new("contrast", Rating, 2.4854, 5.0),
];

pub(super) const EXTINCTION: &[Input] = &[
    Input::new("extinction_pct", Rating, 3.5951, 7.2),
];

pub(super) const FIRE_ABSOLUTE: &[Input] = &[
    Input::new("fire_index", Rating, 1.6264, 3.3),
    Input::new("fire_index", Screening, 4.0881, 8.2),
    Input::new("fire_index", Tent, 2.0669, 4.2),
    Input::new("fire_index", Sun, 22.5648, 45.2),
];

pub(super) const FIRE_RELATIVE: &[Input] = &[
    Input::new("fire_index", Rating, 0.226_795_344_876_525_7, 0.46),
    Input::new("fire_index", Screening, 0.566_381_937_980_251_5, 1.14),
    Input::new("fire_index", Tent, 0.254_779_481_355_290_55, 0.51),
    Input::new("fire_index", Sun, 1.676_225_135_279_323_2, 3.36),
];

pub(super) const OPTIMIZE: &[Input] = &[
    Input::new("contrast", Rating, 3.0, 6.0),
    Input::new("pattern_center_light_mix", RockStack, 15.0, 30.0),
    Input::new("pattern_center_observer_pct", RockStack, 7.0, 14.0),
    Input::new("pattern_center_static_pct", RockStack, 8.0, 16.0),
];

pub(super) const PATTERN: &[Input] = &[
    Input::new("contrast", Rating, 2.4854, 5.0),
    Input::new("pattern_center_flip_pct", RockStack, 3.4781, 7.0),
    Input::new("pattern_center_grain_pct", RockStack, 0.1135, 0.3),
    Input::new("pattern_center_light_mix", RockStack, 14.5219, 29.1),
    Input::new("pattern_center_lit_pct", RockStack, 9.4084, 18.9),
    Input::new("pattern_center_observer_pct", RockStack, 6.6303, 13.3),
    Input::new("pattern_center_static_pct", RockStack, 7.8167, 15.7),
    Input::new("pattern_dark_pocket_pct", RockStack, 0.0, 0.0),
    Input::new("pattern_face_direction_spread_deg", RockStack, 1.2447, 2.5),
    Input::new("pattern_face_edge_pct", RockStack, 0.883, 1.8),
    Input::new("pattern_face_flip_pct", RockStack, 1.01, 2.1),
    Input::new("pattern_face_observer_pct", RockStack, 1.9165, 3.9),
    Input::new("pattern_face_static_pct", RockStack, 2.6818, 5.4),
];

pub(super) const SCINTILLATION: &[Input] = &[
    Input::new("scintillation_pct", Rating, 2.6435, 5.3),
];

pub(super) const TILT: &[Input] = &[
    Input::new("complete/tilt_mean_brilliance_pct/15", CompleteTilt, 0.670_724_868_774_414_1, 1.4),
    Input::new("complete/tilt_mean_extinction_pct/15", CompleteTilt, 0.780_519_485_473_632_8, 1.6),
    Input::new("complete/tilt_mean_windowing_pct/15", CompleteTilt, 0.632_225_036_621_093_8, 1.3),
    Input::new("complete/tilt_mean_brilliance_pct/20", CompleteTilt, 0.584_827_423_095_703_1, 1.2),
    Input::new("complete/tilt_mean_extinction_pct/20", CompleteTilt, 0.684_809_207_916_259_8, 1.4),
    Input::new("complete/tilt_mean_windowing_pct/20", CompleteTilt, 0.539_304_733_276_367_2, 1.1),
    Input::new("complete/tilt_mean_brilliance_pct/30", CompleteTilt, 0.500_537_872_314_453_1, 1.1),
    Input::new("complete/tilt_mean_extinction_pct/30", CompleteTilt, 0.554_944_992_065_429_7, 1.2),
    Input::new("complete/tilt_mean_windowing_pct/30", CompleteTilt, 0.435_035_705_566_406_25, 0.9),
    Input::new("complete/tilt_mean_brilliance_pct/45", CompleteTilt, 0.433_773_040_771_484_4, 0.9),
    Input::new("complete/tilt_mean_extinction_pct/45", CompleteTilt, 0.458_179_473_876_953_1, 1.0),
    Input::new("complete/tilt_mean_windowing_pct/45", CompleteTilt, 0.359_966_278_076_171_9, 0.8),
    Input::new("complete/tilt_mean_brilliance_pct/60", CompleteTilt, 0.389_106_750_488_281_25, 0.8),
    Input::new("complete/tilt_mean_extinction_pct/60", CompleteTilt, 0.375_972_747_802_734_4, 0.8),
    Input::new("complete/tilt_mean_windowing_pct/60", CompleteTilt, 0.336_551_666_259_765_6, 0.7),
    Input::new("complete/tilt_mean_brilliance_pct/90", CompleteTilt, 0.295_856_475_830_078_1, 0.6),
    Input::new("complete/tilt_mean_extinction_pct/90", CompleteTilt, 0.325_371_742_248_535_16, 0.7),
    Input::new("complete/tilt_mean_windowing_pct/90", CompleteTilt, 0.313_682_556_152_343_75, 0.7),
    Input::new("reuse_90_complete/tilt_mean_brilliance_pct/15", ReusedTilt, 0.670_724_868_774_414_1, 1.4),
    Input::new("reuse_90_complete/tilt_mean_extinction_pct/15", ReusedTilt, 0.780_519_485_473_632_8, 1.6),
    Input::new("reuse_90_complete/tilt_mean_windowing_pct/15", ReusedTilt, 0.632_225_036_621_093_8, 1.3),
    Input::new("reuse_90_complete/tilt_mean_brilliance_pct/20", ReusedTilt, 0.584_827_423_095_703_1, 1.2),
    Input::new("reuse_90_complete/tilt_mean_extinction_pct/20", ReusedTilt, 0.684_809_207_916_259_8, 1.4),
    Input::new("reuse_90_complete/tilt_mean_windowing_pct/20", ReusedTilt, 0.539_304_733_276_367_2, 1.1),
    Input::new("reuse_90_complete/tilt_mean_brilliance_pct/30", ReusedTilt, 0.500_537_872_314_453_1, 1.1),
    Input::new("reuse_90_complete/tilt_mean_extinction_pct/30", ReusedTilt, 0.554_944_992_065_429_7, 1.2),
    Input::new("reuse_90_complete/tilt_mean_windowing_pct/30", ReusedTilt, 0.435_035_705_566_406_25, 0.9),
    Input::new("reuse_90_complete/tilt_mean_brilliance_pct/45", ReusedTilt, 0.433_773_040_771_484_4, 0.9),
    Input::new("reuse_90_complete/tilt_mean_extinction_pct/45", ReusedTilt, 0.458_179_473_876_953_1, 1.0),
    Input::new("reuse_90_complete/tilt_mean_windowing_pct/45", ReusedTilt, 0.359_966_278_076_171_9, 0.8),
    Input::new("reuse_90_complete/tilt_mean_brilliance_pct/60", ReusedTilt, 0.389_106_750_488_281_25, 0.8),
    Input::new("reuse_90_complete/tilt_mean_extinction_pct/60", ReusedTilt, 0.375_972_747_802_734_4, 0.8),
    Input::new("reuse_90_complete/tilt_mean_windowing_pct/60", ReusedTilt, 0.336_551_666_259_765_6, 0.7),
    Input::new("reuse_90_complete/tilt_mean_brilliance_pct/90", ReusedTilt, 0.295_856_475_830_078_1, 0.6),
    Input::new("reuse_90_complete/tilt_mean_extinction_pct/90", ReusedTilt, 0.325_371_742_248_535_16, 0.7),
    Input::new("reuse_90_complete/tilt_mean_windowing_pct/90", ReusedTilt, 0.313_682_556_152_343_75, 0.7),
    Input::new("tilt_at_5_windowing_pct", AnchoredTilt, 1.094_375_610_351_562_5, 2.2),
    Input::new("tilt_at_10_windowing_pct", AnchoredTilt, 1.110_172_271_728_515_6, 2.3),
    Input::new("tilt_at_15_windowing_pct", AnchoredTilt, 1.168_609_619_140_625, 2.4),
    Input::new("tilt_at_20_windowing_pct", AnchoredTilt, 1.266_418_457_031_25, 2.6),
    Input::new("common/tilt_mean_extinction_pct/15", CommonTilt, 0.780_518_685_617_757_1, 1.6),
];

pub(super) const WINDOWING: &[Input] = &[
    Input::new("windowing_pct", Rating, 2.9763, 6.0),
];
