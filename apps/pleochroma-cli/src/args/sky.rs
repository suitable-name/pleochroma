//! The options of `metrics` that pick a sky and a head: `--sky`, `--head` and `--hard-head`.

use super::values::Cursor;
use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{Head, STANDARD_HEAD_DEG, Sky},
    optics::raytracer::environment::{MAX_HEAD_SHADOW_DEG, MIN_HEAD_SHADOW_DEG},
};

/// A sky `--sky` names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkyName {
    /// The rated standard: an even dome that stays with the viewer.
    Standard,
    /// The even dome that turns with the stone, as for a viewer who walks around it.
    WalkAround,
    /// The comparison sky with the same light over the whole dome.
    EvenDome,
    /// The comparison sky whose light fades toward the horizon.
    FadingDome,
    /// The comparison sky that is brightest at 45 degrees.
    MidDome,
}

/// The words `--sky` takes, and the sky each stands for.
const SKY_NAMES: [SkyName; 5] = [
    SkyName::Standard,
    SkyName::WalkAround,
    SkyName::EvenDome,
    SkyName::FadingDome,
    SkyName::MidDome,
];

impl SkyName {
    /// The word `--sky` takes for this sky.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::WalkAround => "walk-around",
            Self::EvenDome => "even-dome",
            Self::FadingDome => "fading-dome",
            Self::MidDome => "mid-dome",
        }
    }

    /// The sky of the figures.
    #[must_use]
    pub const fn sky(self) -> Sky {
        match self {
            Self::Standard => Sky::standard(),
            Self::WalkAround => Sky::other_motion(),
            Self::EvenDome => Sky::even_dome(),
            Self::FadingDome => Sky::fading_dome(),
            Self::MidDome => Sky::mid_dome(),
        }
    }

    /// Whether a figure of this sky can have a head with a hard edge: the comparison skies.
    /// The program's own two motions have none.
    const fn takes_a_hard_head(self) -> bool {
        matches!(self, Self::EvenDome | Self::FadingDome | Self::MidDome)
    }

    fn parse(word: &str) -> Result<Self, String> {
        SKY_NAMES
            .into_iter()
            .find(|name| name.word() == word)
            .ok_or_else(|| {
                let words: Vec<&str> = SKY_NAMES.iter().map(|name| name.word()).collect();
                format!(
                    "unknown sky {word:?} (expected one of: {})",
                    words.join(", ")
                )
            })
    }
}

/// The sky and head the command was asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyOptions {
    /// The sky.
    pub sky: SkyName,
    /// The head's half-angle in degrees; 0 is no head.
    pub head_deg: f32,
    /// Whether the head has a hard edge.
    pub hard_head: bool,
}

impl SkyOptions {
    /// The head of the figures.
    #[must_use]
    pub fn head(self) -> Head {
        if self.hard_head {
            Head::hard(self.head_deg)
        } else {
            Head::soft(self.head_deg)
        }
    }

    /// The word for the head's edge.
    #[must_use]
    pub const fn head_edge(self) -> &'static str {
        if self.hard_head { "hard" } else { "soft" }
    }
}

/// The three flags as they are read, one word at a time.
#[derive(Default)]
pub(super) struct SkyFlags {
    sky: Option<SkyName>,
    head_deg: Option<f32>,
    hard_head: bool,
}

impl SkyFlags {
    /// Takes `word` and its value if it is one of the three flags.
    pub(super) fn take(&mut self, word: &str, cursor: &mut Cursor<'_>) -> Result<bool, String> {
        match word {
            "--sky" => self.sky = Some(SkyName::parse(cursor.value("--sky")?)?),
            "--head" => self.head_deg = Some(parse_head(cursor.number("--head")?)?),
            "--hard-head" => self.hard_head = true,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The options, `None` when none of the flags was given. `table_csv` says that the CSV is
    /// the table of `--ri-range`, which has no place for them or for `--precision`.
    pub(super) fn finish(
        self,
        table_csv: bool,
        precision: bool,
    ) -> Result<Option<SkyOptions>, String> {
        let given = self.sky.is_some() || self.head_deg.is_some() || self.hard_head;
        if table_csv && (given || precision) {
            return Err(
                "with --ri-range, --csv is the table of the range: leave out --sky, --head, \
                 --hard-head and --precision"
                    .to_string(),
            );
        }
        if !given {
            return Ok(None);
        }
        let sky = self.sky.unwrap_or(SkyName::Standard);
        if self.hard_head && !sky.takes_a_hard_head() {
            return Err(format!(
                "--hard-head needs --sky even-dome, fading-dome or mid-dome: the {} sky is one \
                 of this program's own motions, and no figure of those has a hard head edge",
                sky.word()
            ));
        }
        Ok(Some(SkyOptions {
            sky,
            head_deg: self.head_deg.unwrap_or(STANDARD_HEAD_DEG),
            hard_head: self.hard_head,
        }))
    }
}

/// The angle of `--head`: 0, or a size the head shadow takes unchanged.
fn parse_head(degrees: f64) -> Result<f32, String> {
    let narrowed = f64_to_f32(degrees);
    let offered = (MIN_HEAD_SHADOW_DEG..=MAX_HEAD_SHADOW_DEG).contains(&narrowed);
    if degrees == 0.0 || offered {
        Ok(narrowed)
    } else {
        Err(format!(
            "--head takes 0 (no head) or {MIN_HEAD_SHADOW_DEG} to {MAX_HEAD_SHADOW_DEG} degrees, \
             not {degrees}"
        ))
    }
}
