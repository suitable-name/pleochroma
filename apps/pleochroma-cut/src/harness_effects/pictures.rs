//! Picture files the harness writes by hand.

/// A Radiance picture (`.hdr`) of one pixel with these RGBE bytes; an exponent of 0 is black.
#[must_use]
pub fn one_pixel_hdr(rgbe: [u8; 4]) -> Vec<u8> {
    const HEADER: &[u8] = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 1\n";
    [HEADER, &rgbe].concat()
}

#[cfg(test)]
mod tests {
    use pleochroma::renderer::env_map::EnvironmentMap;

    use super::one_pixel_hdr;

    #[test]
    fn a_one_pixel_picture_is_read_as_the_app_reads_it() {
        let red = one_pixel_hdr([0x40, 0x80, 0x80, 0x81]);
        let black = one_pixel_hdr([0; 4]);
        assert!(EnvironmentMap::from_hdr_bytes(&red).is_ok());
        assert!(EnvironmentMap::from_hdr_bytes(&black).is_ok());
        assert_eq!(red.len(), 49);
        assert_eq!(red[45..], [0x40, 0x80, 0x80, 0x81]);
        assert_ne!(red, one_pixel_hdr([0xc0, 0x80, 0x80, 0x81]));
        assert!(EnvironmentMap::from_hdr_bytes(&red[..red.len() - 4]).is_err());
    }
}
