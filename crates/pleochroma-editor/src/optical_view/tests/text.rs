use super::super::text::{STONE_POSE_REASON, optical_limitations, optical_refusal};
use pleochroma::optics::{materials::GemMaterial, raytracer::LightingPreset};

/// The scattering sentence names only scattering when the stone does not glow, and keeps the
/// longer sentence naming the glow under its own emission when it does.
#[test]
fn the_limitations_never_name_fluorescence_without_it() {
    let scattering = GemMaterial::diamond().with_scattering(0.25, 0.0);
    let plain = optical_limitations(&scattering, false, LightingPreset::LightTent, false);
    assert!(plain.contains("Scattering is not included."), "{plain}");
    assert!(
        !plain.to_lowercase().contains(concat!("fluor", "esc")),
        "{plain}"
    );
    assert!(!plain.contains("glow under its own emission"), "{plain}");
    let glowing = optical_limitations(&scattering, false, LightingPreset::LightTent, true);
    assert!(
        glowing.contains("Scattering and glow under its own emission are not included."),
        "{glowing}"
    );
    assert!(
        !glowing.contains("Scattering is not included."),
        "{glowing}"
    );

    // A clear stone says neither, and the notices keep their order and wording.
    let clear = optical_limitations(
        &GemMaterial::diamond(),
        false,
        LightingPreset::LightTent,
        false,
    );
    assert!(!clear.contains("Scattering"), "{clear}");
    assert!(
        clear.starts_with(
            "Branches below one thousandth stop. Limits or an unsolved crossing can stop a path \
             earlier. Light left untraced is Unresolved. Not spectral pixel attribution."
        ),
        "{clear}"
    );
    // Both rays of a birefringent stone are followed, so nothing says otherwise.
    let mut split = GemMaterial::diamond();
    split.birefringence_delta = 0.009;
    let split_line = optical_limitations(&split, false, LightingPreset::LightTent, false);
    assert_eq!(split_line, clear);
    assert!(
        clear.ends_with("Surface glare is not part of these internal light-path classes."),
        "{clear}"
    );
    // An HDR map or a Studio-model preset adds the observer-shadow notice; other presets do not.
    let studio = optical_limitations(
        &GemMaterial::diamond(),
        false,
        LightingPreset::IlluminantA,
        false,
    );
    assert!(
        studio.contains("The analytical observer shadow uses the standard cone for Studio/HDR."),
        "{studio}"
    );
    let mapped = optical_limitations(
        &GemMaterial::diamond(),
        true,
        LightingPreset::LightTent,
        false,
    );
    assert!(
        mapped.contains("The analytical observer shadow uses the standard cone for Studio/HDR."),
        "{mapped}"
    );
    let tent = optical_limitations(
        &GemMaterial::diamond(),
        false,
        LightingPreset::LightTent,
        false,
    );
    assert!(!tent.contains("observer shadow"), "{tent}");
    // Other material properties add their own notices.
    let rounded = GemMaterial::diamond().with_edge_rounding(0.05);
    let rounded_line = optical_limitations(&rounded, false, LightingPreset::LightTent, false);
    assert!(
        rounded_line.contains("Sharp interfaces; rounding is not included."),
        "{rounded_line}"
    );
}

#[test]
fn the_refusals_keep_their_words() {
    let no_geometry = optical_refusal(None, false, false, false, LightingPreset::LightTent);
    assert_eq!(no_geometry.as_deref(), Some("No solved geometry"));
    let posed = optical_refusal(None, true, true, false, LightingPreset::LightTent);
    assert_eq!(posed.as_deref(), Some("Not with a Stone Pose"));
    assert_eq!(posed.as_deref(), Some(STONE_POSE_REASON));
    let aset =
        optical_refusal(None, true, false, false, LightingPreset::Aset).expect("ASET is refused");
    assert_eq!(
        aset,
        "ASET already uses diagnostic colors; select another lighting preset"
    );
    assert!(aset.contains("colors"), "{aset}");
    assert!(
        !aset.to_lowercase().contains(concat!("col", "our")),
        "{aset}"
    );

    assert_eq!(
        optical_refusal(None, true, false, false, LightingPreset::LightTent),
        None,
        "a clear scene runs"
    );
    assert_eq!(
        optical_refusal(None, true, false, true, LightingPreset::Aset),
        None,
        "an HDR map replaces the ASET preset"
    );
    assert_eq!(
        optical_refusal(
            Some("Material cannot be resolved"),
            true,
            false,
            false,
            LightingPreset::LightTent
        )
        .as_deref(),
        Some("Material cannot be resolved"),
        "an unresolved material keeps its own reason"
    );
    // The checks run in their order: material, stone, pose, ASET.
    assert_eq!(
        optical_refusal(Some("x"), false, true, false, LightingPreset::Aset).as_deref(),
        Some("x")
    );
    assert_eq!(
        optical_refusal(None, false, true, false, LightingPreset::Aset).as_deref(),
        Some("No solved geometry")
    );
    assert_eq!(
        optical_refusal(None, true, true, false, LightingPreset::Aset).as_deref(),
        Some("Not with a Stone Pose")
    );
}
