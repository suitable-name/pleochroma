//! Planner integration of rough color.
//!
//! Moves a rough's color zones into the frame of each planned stone, chooses the pose that
//! shows the wanted color face-up, adopts a stone as a design with a zoned custom material,
//! and holds the text and byte formats of the vault's side tables.
//!
//! Pure data and geometry: no database, no UI. The application layer
//! (`pleochroma-cut`'s `gui::rough_colour::store`) reads and writes the vault tables with these
//! codecs.
//!
//! * [`frame`]: the rough-to-stone rigid map and a stone's box-symmetric poses
//!   ([`pose_variant`]);
//! * [`pose`]: the cheap face-up predictor and the pose choice ([`FaceUpPredictor`],
//!   [`choose_pose`], [`PoseGoal`]);
//! * [`adopt`]: the adopted materials ([`adopt_colour`]) and the
//!   "relative to stone" scaling ([`resolve_relative`], [`make_relative`]);
//! * [`codec`]: JSON for the zones and the fit report, and the [`RoughColour`] record;
//! * [`photo`]: the cached working-resolution photos of a view.

pub mod adopt;
pub mod codec;
pub mod frame;
pub mod photo;
pub mod pose;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_photo;

pub use adopt::{
    ADOPTED_SUFFIX, AdoptedColour, StonePlacement, adopt_colour, base_zone_bands, make_relative,
    resolve_relative,
};
// Reached by the tests only (the crate's code uses them through their modules).
#[cfg(test)]
use adopt::adopted_material_name;
pub use codec::{
    CodecError, RoughColour, ZONING_FORMAT_VERSION, check_version, decode_zoned, encode_zoned,
};
#[cfg(test)]
pub(crate) use codec::{MAX_TEXT_BYTES, decode_fit, encode_fit};
pub use frame::{DesignPlacement, POSE_COUNT, pose_variant};
#[cfg(test)]
use frame::{rough_to_stone_frame, zones_in_stone_frame};
#[cfg(test)]
use photo::MAX_CACHED_PIXELS;
pub use photo::{
    PhotoBlob, PhotoBlobRef, PhotoCodecError, PhotoEncoding, blobs_from_resampled,
    resampled_from_blobs,
};
pub use pose::{CROWN_FRACTION, FaceUp, FaceUpPredictor, PoseGoal, choose_pose, choose_poses};
