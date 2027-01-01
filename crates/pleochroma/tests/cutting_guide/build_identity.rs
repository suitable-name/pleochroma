pub const fn build_identity() -> (&'static str, &'static str) {
    (pleochroma::BUILD_ID, pleochroma::SOURCE_HASH)
}
