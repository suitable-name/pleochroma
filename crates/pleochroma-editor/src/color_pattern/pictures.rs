//! The pictures a Color Pattern window keeps: a bounded number, whatever the picture type.

use std::collections::{HashMap, VecDeque};

/// How many color planes are kept.
pub const KEPT_PLANES: usize = 12;

/// The color planes used last, by whole hue degree.
///
/// The newest use comes first.
#[derive(Debug)]
pub struct PlaneCache<T>(VecDeque<(i32, T)>);

impl<T> Default for PlaneCache<T> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<T> PlaneCache<T> {
    /// Keeps `plane` as the plane of `degree`; the one used longest ago goes when the cache is
    /// full.
    pub fn put(&mut self, degree: i32, plane: T) {
        self.0.retain(|(held, _)| *held != degree);
        self.0.push_front((degree, plane));
        self.0.truncate(KEPT_PLANES);
    }

    /// How many planes are held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no plane is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<T: Clone> PlaneCache<T> {
    /// The plane of `degree`, which counts as used now.
    pub fn get(&mut self, degree: i32) -> Option<T> {
        let at = self.0.iter().position(|(held, _)| *held == degree)?;
        let entry = self.0.remove(at)?;
        let plane = entry.1.clone();
        self.0.push_front(entry);
        Some(plane)
    }
}

/// One thumbnail per gallery tile, with the key of what it shows.
#[derive(Debug)]
pub struct TileThumbs<T>(HashMap<String, (u64, T)>);

impl<T> Default for TileThumbs<T> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<T> TileThumbs<T> {
    /// Keeps `picture` as the thumbnail of tile `id`, in the place of the one before.
    pub fn keep(&mut self, id: String, key: u64, picture: T) {
        self.0.insert(id, (key, picture));
    }

    /// Drops the thumbnails of the tiles that are not listed.
    pub fn drop_unlisted(&mut self, ids: &[&str]) {
        self.0.retain(|id, _| ids.contains(&id.as_str()));
    }

    /// How many thumbnails are held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether no thumbnail is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<T: Clone> TileThumbs<T> {
    /// The thumbnail of tile `id`, when it is the one of `key`.
    #[must_use]
    pub fn held(&self, id: &str, key: u64) -> Option<T> {
        self.0
            .get(id)
            .filter(|(kept, _)| *kept == key)
            .map(|(_, picture)| picture.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cache holding degrees 0 to 11, each with its degree as the picture.
    fn twelve() -> PlaneCache<u32> {
        let mut planes = PlaneCache::default();
        for (degree, picture) in (0..12).zip(0_u32..) {
            planes.put(degree, picture);
        }
        planes
    }

    #[test]
    fn the_planes_used_last_are_kept_and_no_more() {
        let mut planes = twelve();
        for (degree, picture) in (0..12).zip(0_u32..) {
            assert_eq!(planes.get(degree), Some(picture), "{degree}");
        }
        planes.put(12, 12);
        assert_eq!(planes.get(0), None, "used longest ago");
        assert_eq!(planes.len(), KEPT_PLANES);

        let mut planes = twelve();
        assert_eq!(planes.get(0), Some(0));
        planes.put(12, 12);
        assert_eq!(planes.get(0), Some(0));
        assert_eq!(planes.get(1), None);

        planes.put(5, 500);
        assert_eq!(planes.get(5), Some(500));
        assert_eq!(planes.len(), 12);

        for (degree, picture) in (0..360).zip(0_u32..) {
            planes.put(degree, picture);
        }
        assert_eq!(planes.len(), 12);
        for degree in 348..360 {
            assert!(planes.get(degree).is_some(), "{degree}");
        }
        assert_eq!(planes.get(347), None);

        assert_eq!(planes.get(400), None);
        assert!(PlaneCache::<u32>::default().is_empty());
    }

    #[test]
    fn a_tile_has_one_thumbnail() {
        let mut thumbs = TileThumbs::default();
        thumbs.keep("a".to_owned(), 1, 10_u32);
        thumbs.keep("a".to_owned(), 2, 20);
        thumbs.keep("b".to_owned(), 1, 30);
        assert_eq!(thumbs.held("a", 1), None);
        assert_eq!(thumbs.held("a", 2), Some(20));
        assert_eq!(thumbs.held("c", 1), None);
        assert_eq!(thumbs.len(), 2);
        thumbs.drop_unlisted(&["b", "z"]);
        assert_eq!(thumbs.held("a", 2), None);
        assert_eq!(thumbs.held("b", 1), Some(30));
        thumbs.drop_unlisted(&[]);
        assert!(thumbs.is_empty());
    }
}
