/// An early Pentalume Sapphire design with freely optimized depths and some floating tiers.
///
/// The published `designs/Pentalume_Sapphire/Pentalume_Sapphire.asc` contains the meet-point
/// re-issue (`PENTALUME_REISSUE`). The cut-meets, explore and optics-hint tests share this
/// earlier fixture.
pub const PENTALUME_FREED: &str = "\
GemCad 5.0
g 80 0
y 5 y
I 1.7680773735046387
H Pentalume Sapphire
H Designed by Niklas Gussek
a -43 0.7130808923813132 0 n P1_Five_broad_mains 16 32 48 64
a -40.5 0.7661935481511087 8 n P2_Five_corner_guards 24 40 56 72
a -44 0.7955073176906 76 n P3_Ten_shoulder_splits 4 12 20 28 36 44 52 60 68
a 90 1 0 n G1_Five_long_sides 16 32 48 64 G Set stone size.
a 90 1.13 8 n G2_Five_clipping_flats 24 40 56 72
a 34 0.5944270003043362 0 n C1_Five_broad_bezels 16 32 48 64
a 30 0.6018060796608384 8 n C2_Five_corner_bezels 24 40 56 72
a 33 0.6346315320439263 76 n C3_Ten_shoulder_facets 4 12 20 28 36 44 52 60 68
a 0 0.35 n Table
";
