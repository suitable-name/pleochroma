//! The two exact stones of the ledger tests: the Plate and the Roof.
//!
//! They are given as outward unit normals and distances from the origin. The ledger's tests and
//! the golden's writer build their planes from these tables.

/// Half the width of the Plate along x and along z.
pub const PLATE_HALF_WIDTH: f32 = 4.0;
/// Half the thickness of the Plate: it is 1 thick and 8 wide.
pub const PLATE_HALF_THICKNESS: f32 = 0.5;
/// Half the depth of the Roof from the table to the ridge: it is 1 deep.
pub const ROOF_HALF_DEPTH: f32 = 0.5;
/// Half the width of the table across the ridge; at 45 degrees it is the depth.
pub const ROOF_HALF_WIDTH: f32 = 1.0;
/// Half the length of the ridge: it is 4 long, four times the depth.
pub const ROOF_HALF_LENGTH: f32 = 2.0;

/// The planes of the Plate: table, bottom, then the walls +x, -x, +z and -z.
pub const PLATE: [([f32; 3], f32); 6] = [
    ([0.0, 1.0, 0.0], PLATE_HALF_THICKNESS),
    ([0.0, -1.0, 0.0], PLATE_HALF_THICKNESS),
    ([1.0, 0.0, 0.0], PLATE_HALF_WIDTH),
    ([-1.0, 0.0, 0.0], PLATE_HALF_WIDTH),
    ([0.0, 0.0, 1.0], PLATE_HALF_WIDTH),
    ([0.0, 0.0, -1.0], PLATE_HALF_WIDTH),
];

/// The part of a unit normal at 45 degrees.
const PART: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// The planes of the Roof: table, the slope on the -x side, the slope on the +x side, then the
/// end walls +z and -z. Both slopes pass through the ridge, the line `x = 0, y = -0.5`.
pub const ROOF: [([f32; 3], f32); 5] = [
    ([0.0, 1.0, 0.0], ROOF_HALF_DEPTH),
    ([-PART, -PART, 0.0], ROOF_HALF_DEPTH * PART),
    ([PART, -PART, 0.0], ROOF_HALF_DEPTH * PART),
    ([0.0, 0.0, 1.0], ROOF_HALF_LENGTH),
    ([0.0, 0.0, -1.0], ROOF_HALF_LENGTH),
];
