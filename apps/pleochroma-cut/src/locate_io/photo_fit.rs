//! Whether a photo shows the whole picture of a camera, and the words for one that does not.
//!
//! A mark is a position on the picture, so a photo that is a reduced or enlarged copy of the
//! camera's picture works exactly. A crop or a turned photo cannot be right.

/// Whether a photo of `photo` pixels shows the whole picture of a camera of `camera` pixels, at
/// that size or at another one. Resizing rounds a side to a whole pixel.
#[must_use]
pub fn same_shape(photo: [u32; 2], camera: [u32; 2]) -> bool {
    if photo.contains(&0) || camera.contains(&0) {
        return false;
    }
    let (long, short) = if camera[0] >= camera[1] {
        (0, 1)
    } else {
        (1, 0)
    };
    // The other side of the photo is `photo[long] * camera[short] / camera[long]`, within one
    // pixel; both sides of the comparison are multiplied by `camera[long]`.
    let have = u64::from(photo[short]) * u64::from(camera[long]);
    let want = u64::from(photo[long]) * u64::from(camera[short]);
    have.abs_diff(want) <= u64::from(camera[long])
}

/// Why the photo cannot be used for this view, short enough for its row.
#[must_use]
pub fn misfit(photo: [u32; 2], camera: [u32; 2]) -> Option<String> {
    (!same_shape(photo, camera)).then(|| {
        format!(
            "{} x {} px does not fit the rig's {} x {} px",
            photo[0], photo[1], camera[0], camera[1]
        )
    })
}

/// The refusal of a photo that is being loaded: the file `file` of `photo` pixels, for the view
/// `view` of `camera` pixels. `place` is where the cutter corrects the view's image size.
#[must_use]
pub fn refusal(
    file: &str,
    photo: [u32; 2],
    view: &str,
    camera: [u32; 2],
    place: &str,
) -> String {
    format!(
        "{file} is {} x {} px, but the view \"{view}\" of the rig is {} x {} px. Use a photo of \
         the same shape, or correct the image size of the view in {place}",
        photo[0], photo[1], camera[0], camera[1]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reduced_copy_fits_and_a_crop_or_a_turned_photo_does_not() {
        let camera = [4000, 3000];
        for photo in [
            [4000, 3000],
            [2000, 1500],
            [1333, 1000],
            [1334, 1000],
            [8000, 6000],
            [2000, 1501],
        ] {
            assert!(same_shape(photo, camera), "{photo:?}");
        }
        for photo in [
            [2000, 1000],
            [3000, 4000],
            [2000, 1502],
            [0, 0],
            [0, 3000],
            [4000, 0],
        ] {
            assert!(!same_shape(photo, camera), "{photo:?}");
        }
        assert!(same_shape([1500, 2000], [3000, 4000]));
        assert!(!same_shape([2000, 1500], [3000, 4000]));
        for camera in [[0, 3000], [4000, 0]] {
            assert!(!same_shape([4000, 3000], camera), "{camera:?}");
        }
        assert_eq!(
            misfit([2000, 1000], camera),
            Some("2000 x 1000 px does not fit the rig's 4000 x 3000 px".to_owned())
        );
        assert_eq!(misfit([2000, 1500], camera), None);
    }
}
