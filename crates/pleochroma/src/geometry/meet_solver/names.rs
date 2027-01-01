//! Resolving stated `"Meet <names>"` text against a design's tiers.
//!
//! [`MeetNameResolver`] is the one place the informal reference styles
//! (unnamed girdle/culet/table references, compound `"1-2-G1"` vertex specs,
//! connective prose, case and side-prefix mismatches) get handled, so the solve
//! pipeline itself only ever deals with resolved tier indices.

use std::collections::BTreeMap;

use super::{
    MeetTierInput, SolveControl, SolveError,
    anchors::explicit_table_or_culet,
    blocks::{Block, classify_blocks},
};

/// Outcome of resolving one stated `"Meet ..."` token against a design's tiers.
///
/// Produced by [`MeetNameResolver::resolve_token`]; see that type's doc comment for
/// the rule set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenResolution {
    /// The token names one or more real tiers. A simple token (`"P1"`) names one; a
    /// compound vertex spec (`"1-2-G1"`) names each of its components' tiers.
    Tiers(Vec<usize>),
    /// A compound token in which only some components named real tiers -- the
    /// resolved subset is still returned (a partial constraint is still a
    /// constraint), but the token as a whole did not fully resolve.
    Partial(Vec<usize>),
    /// A recognized non-facet word: a meet-*point* reference (`"PCP"`, `"TCP"`,
    /// `"centerpoint"`, `"apex"`, `"keel"`) or connective prose (`"at"`,
    /// `"corner"`, `"index"`, `"level"`). Names no tier, but its presence should
    /// not count against the rest of the instruction resolving.
    Ignorable,
    /// Not a recognized word and no tier bears the name under any matching rule.
    Unresolved,
}

/// Everything [`MeetNameResolver::resolve_names`] extracts from one tier's stated
/// meet-name list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedNames {
    /// Every distinct tier index the names resolved to, ascending.
    pub refs: Vec<usize>,
    /// True iff every token either resolved to a tier or was [ignorable]
    /// (`TokenResolution::Ignorable`), *and* at least one token actually resolved
    /// to a tier -- the definition of the `MeetNamed-resolved` reporting bucket.
    ///
    /// [ignorable]: TokenResolution::Ignorable
    pub fully: bool,
    /// Individual components in spelling order, including repeated tier references.
    pub parts: Vec<NamePart>,
}

/// One component of a stated meet instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamePart {
    /// Spelling from the instruction.
    pub text: String,
    /// Whether this component supplies a facet or point reference.
    pub kind: NamePartKind,
}

/// How a component of a stated meet instruction was understood.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamePartKind {
    /// Tier index in schedule order.
    Tier(usize),
    /// A recognized point, such as a pointed pavilion's culet.
    Point,
    /// Connective prose.
    Prose,
    /// An unrecognized name.
    Unknown,
}

/// Non-facet words that appear inside real hand-typed `"Meet ..."` prose. Two
/// kinds: meet-*point* references that name a point rather than a facet
/// (`"PCP"` = pavilion culet point, `"TCP"` = table center point, `"apex"`,
/// `"keel"`), and connective prose (`"Meet at corner of 1-2-G1"`, `"Meet 1 and
/// 2 at index 96"`). Matched case-insensitively, only after name matching
/// has failed, so a real tier name always wins.
const IGNORABLE_MEET_WORDS: &[&str] = &[
    "all",
    "and",
    "apex",
    "at",
    "between",
    "center",
    "centerpoint",
    "corner",
    "corners",
    "cp",
    "cut",
    "edge",
    "facet",
    "facets",
    "form",
    "frosted",
    "gmp",
    "index",
    "keel",
    "leave",
    "level",
    "line",
    "lines",
    "meet",
    "mp",
    "note",
    "of",
    "on",
    "or",
    "pcp",
    "point",
    "points",
    "preform",
    "see",
    "tcp",
    "the",
    "tip",
    "to",
    "top",
    "with",
];

/// The first tier (file order) bearing one name: overall, and on each side of the girdle.
#[derive(Clone, Copy)]
struct NameSlots {
    first: usize,
    crown: Option<usize>,
    pavilion: Option<usize>,
}

impl NameSlots {
    /// The slots of a name whose first bearer is tier `index`, no side recorded yet.
    const fn new(index: usize) -> Self {
        Self {
            first: index,
            crown: None,
            pavilion: None,
        }
    }

    /// Notes that tier `index` of `block` bears the name; the first tier of a side stays.
    fn record(&mut self, index: usize, block: Block) {
        let side = match block {
            Block::Crown => &mut self.crown,
            Block::Pavilion => &mut self.pavilion,
            Block::Girdle => return,
        };
        side.get_or_insert(index);
    }

    /// The first bearer on `side`; `None` for the girdle, which no rule asks for.
    const fn on(self, side: Block) -> Option<usize> {
        match side {
            Block::Crown => self.crown,
            Block::Pavilion => self.pavilion,
            Block::Girdle => None,
        }
    }
}

/// Resolves the hand-typed facet-name tokens of `"Meet <names>"` instructions
/// against a design's tiers.
///
/// Meet text is free prose, and many name tokens do not match a stored tier name
/// literally. Each common failing form gets a rule here, applied in order. An exact
/// match always wins, so no fallback shadows a real name:
///
/// 1. **Exact name match** (first tier in file order), then
///    **ASCII-case-insensitive** match (`"b"` vs a tier named `"B"`).
/// 2. **Girdle references**: the girdle tier routinely carries no name at all,
///    while the text calls it `"girdle"`/`"Girdle"`, bare `"g"`/`"G"`, or
///    `"G1"`/`"g2"`. Falls back to the design's girdle tier -- unless a tier
///    really bears that name (rule 1 catches those first), or the token is a bare
///    letter that the design's `C`-numbered crown tiers reach (`"G"` with a `C7`,
///    see rule 7).
/// 3. **Culet / table references**: resolved to the design's explicit flat culet
///    or table tier when it has one. A `"culet"` reference on a pointed pavilion
///    names the pavilion's closing *point*, not a facet -- ignorable, same as
///    `"PCP"`.
/// 4. **Ignorable words** ([`IGNORABLE_MEET_WORDS`]): meet-point references and
///    connective prose.
/// 5. **Side-prefix stripping**: `"P1"` stated where the pavilion tiers are named
///    bare `"1"`, `"2"`, ... (`P`/`C` prefix + rest matches a tier of that block).
/// 6. **Plural stripping**: `"Stars"` stated for a tier named `"Star"`.
/// 7. **Bare letters**: `"A"` for `C1`, `"B"` for `C2`, and so on, when the crown tier
///    of that number exists.
///
/// Compound vertex specs such as `"1-2-G1"` are split into components before
/// applying aliases. An exact whole tier name, such as `"c4-m"`, takes precedence.
///
/// Name indices retain the first tier in file order within each matching rule. A rule that
/// asks for a side (5 and 7, and the digit labels `"1"` for `P1`) takes the first tier of
/// that side, so a tier of the other side bearing the same name earlier never hides it.
pub struct MeetNameResolver<'a> {
    exact_names: BTreeMap<&'a str, NameSlots>,
    folded_names: BTreeMap<String, NameSlots>,
    /// The design's girdle tier: the first tier at >= 85 degrees, `None` when there is none.
    girdle_tier: Option<usize>,
    /// Explicit flat culet tier ([`explicit_table_or_culet`]), if the design has
    /// one (most pavilions are pointed and have none).
    culet_tier: Option<usize>,
    /// Explicit flat table tier, if the design has one.
    table_tier: Option<usize>,
}

/// What a resolver loop polls between units of work: `Some(error)` ends it. A caller that
/// cannot stop passes [`NeverStops`], whose error type is uninhabited, so "never cancels"
/// holds by type and needs no `expect`.
pub(super) trait StopPoll {
    /// The error a stop produces.
    type Stop;
    /// `Some` when the work must end now.
    fn stop(&self) -> Option<Self::Stop>;
}

impl StopPoll for SolveControl<'_> {
    type Stop = SolveError;

    fn stop(&self) -> Option<SolveError> {
        self.is_cancelled().then_some(SolveError::Cancelled)
    }
}

/// The poll of a caller that has no cancellation.
pub(super) struct NeverStops;

impl StopPoll for NeverStops {
    type Stop = std::convert::Infallible;

    fn stop(&self) -> Option<std::convert::Infallible> {
        None
    }
}

#[cfg(feature = "meet-resolver-probe")]
thread_local! {
    /// How many resolvers the calling thread has built: the probe a test differences to show
    /// a caller builds one resolver for a whole design and not one per tier. Per thread, so
    /// tests running in parallel never disturb each other's reading.
    static RESOLVERS_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<'a> MeetNameResolver<'a> {
    /// How many resolvers the calling thread has built so far ([`Self::new`] counts one each).
    /// A probe for tests: difference two readings around the call under test. Only with the
    /// `meet-resolver-probe` feature, which dev-dependencies turn on.
    #[cfg(feature = "meet-resolver-probe")]
    #[must_use]
    pub fn built_on_this_thread() -> usize {
        RESOLVERS_BUILT.with(std::cell::Cell::get)
    }

    /// Builds the resolver for one design's tier list (schedule file order).
    #[must_use]
    pub fn new(tiers: &'a [MeetTierInput]) -> Self {
        let Ok(resolver) = Self::with_blocks(tiers, &classify_blocks(tiers), &NeverStops);
        resolver
    }

    pub(super) fn with_blocks<P: StopPoll>(
        tiers: &'a [MeetTierInput],
        blocks: &[Block],
        control: &P,
    ) -> Result<Self, P::Stop> {
        #[cfg(feature = "meet-resolver-probe")]
        RESOLVERS_BUILT.with(|built| built.set(built.get() + 1));
        let mut exact_names = BTreeMap::new();
        let mut folded_names = BTreeMap::new();
        for (index, tier) in tiers.iter().enumerate() {
            for name in &tier.names {
                if let Some(stop) = control.stop() {
                    return Err(stop);
                }
                exact_names
                    .entry(name.as_str())
                    .or_insert_with(|| NameSlots::new(index))
                    .record(index, blocks[index]);
                folded_names
                    .entry(name.to_ascii_lowercase())
                    .or_insert_with(|| NameSlots::new(index))
                    .record(index, blocks[index]);
            }
        }
        // 85 degrees is a naming heuristic, not a geometric girdle test: it picks
        // the tier that bare tokens like "G" resolve to, and accepts steep
        // near-girdle tiers that `classify_blocks`' exact-horizontal threshold
        // (`|cos theta| <= 1e-6`) and `girdle::GIRDLE_NORMAL_Y_EPSILON` (1e-3 on
        // `f32` normals) would both classify as crown or pavilion.
        // A tier `classify_blocks` calls girdle is always at >= 85 degrees, so no other
        // tier (a table or crown tier that happens to be the first scale reference) can
        // stand in for a missing girdle.
        let girdle_tier = tiers.iter().position(|t| t.angle_deg.abs() >= 85.0);
        let culet_tier = explicit_table_or_culet(tiers, blocks, Block::Pavilion);
        let table_tier = explicit_table_or_culet(tiers, blocks, Block::Crown);
        Ok(Self {
            exact_names,
            folded_names,
            girdle_tier,
            culet_tier,
            table_tier,
        })
    }

    /// First tier (file order) bearing `token` as a name, exact then
    /// ASCII-case-insensitive.
    fn name_match(&self, token: &str) -> Option<usize> {
        self.exact_names
            .get(token)
            .or_else(|| self.folded_names.get(&token.to_ascii_lowercase()))
            .map(|slots| slots.first)
    }

    /// First tier of `side` bearing `token` as a name, exact then ASCII-case-insensitive.
    fn name_match_in(&self, token: &str, side: Block) -> Option<usize> {
        self.exact_names
            .get(token)
            .and_then(|slots| slots.on(side))
            .or_else(|| {
                self.folded_names
                    .get(&token.to_ascii_lowercase())
                    .and_then(|slots| slots.on(side))
            })
    }

    /// Resolves one non-compound token (no hyphen splitting). See the type-level
    /// doc comment for the rule order.
    fn resolve_simple(&self, token: &str) -> NamePartKind {
        if let Some(i) = self.name_match(token) {
            return NamePartKind::Tier(i);
        }
        let lower = token.to_ascii_lowercase();

        // Girdle references: "girdle", bare "g"/"G", "G1"/"g2"-style tokens.
        let girdleish = lower == "girdle"
            || (lower.as_bytes().first() == Some(&b'g')
                && lower.as_bytes()[1..].iter().all(u8::is_ascii_digit));
        // A bare letter that the design's `C`-numbered crown tiers reach is a crown label
        // ("G" for `C7`), read by the letter rule below, not the girdle.
        if girdleish
            && self.bare_letter_crown_tier(token).is_none()
            && let Some(g) = self.girdle_tier
        {
            return NamePartKind::Tier(g);
        }
        if lower == "culet" {
            // A flat culet tier when the design has one; otherwise the token names
            // the pavilion's closing point -- a point reference, like "PCP".
            return self
                .culet_tier
                .map_or(NamePartKind::Point, NamePartKind::Tier);
        }
        if lower == "table"
            && let Some(t) = self.table_tier
        {
            return NamePartKind::Tier(t);
        }
        if IGNORABLE_MEET_WORDS.contains(&lower.as_str()) {
            return match lower.as_str() {
                "apex" | "center" | "centerpoint" | "cp" | "gmp" | "keel" | "mp" | "pcp"
                | "point" | "points" | "tcp" | "tip" => NamePartKind::Point,
                _ => NamePartKind::Prose,
            };
        }
        // Side-prefix stripping: "P1" -> the pavilion tier named "1" (likewise "C").
        let mut chars = token.chars();
        if let Some(first) = chars.next() {
            let want = match first {
                'P' | 'p' => Some(Block::Pavilion),
                'C' | 'c' => Some(Block::Crown),
                _ => None,
            };
            let rest = chars.as_str();
            if let Some(want) = want
                && !rest.is_empty()
                && let Some(i) = self.name_match_in(rest, want)
            {
                return NamePartKind::Tier(i);
            }
        }
        // Plural stripping: "Stars" -> a tier named "Star".
        if token.len() > 2
            && let Some(stripped) = token.strip_suffix(['s', 'S'])
            && let Some(i) = self.name_match(stripped)
        {
            return NamePartKind::Tier(i);
        }
        // Bare labels: "1" -> pavilion tier named "P1" (or "PF1"); "A" -> crown tier
        // named "C1", "B" -> "C2".
        if !token.is_empty() && token.chars().all(|c| c.is_ascii_digit()) {
            let pavilion_name = format!("P{token}");
            if let Some(i) = self.name_match_in(&pavilion_name, Block::Pavilion) {
                return NamePartKind::Tier(i);
            }
            let pavilion_f_name = format!("PF{token}");
            if let Some(i) = self.name_match_in(&pavilion_f_name, Block::Pavilion) {
                return NamePartKind::Tier(i);
            }
        }
        if let Some(i) = self.bare_letter_crown_tier(token) {
            return NamePartKind::Tier(i);
        }
        NamePartKind::Unknown
    }

    /// The crown tier a bare letter token labels: `"A"` for `C1`, `"B"` for `C2`, and so
    /// on. `None` for any other token and for a letter no crown tier of that number
    /// bears.
    fn bare_letter_crown_tier(&self, token: &str) -> Option<usize> {
        if token.len() != 1 {
            return None;
        }
        let c = token.chars().next()?;
        if !c.is_ascii_alphabetic() {
            return None;
        }
        let letter_idx = (c.to_ascii_uppercase() as u8).saturating_sub(b'A') + 1;
        let c_cand = format!("C{letter_idx}");
        self.name_match_in(&c_cand, Block::Crown)
    }

    /// Resolves one token, including compound corner references such as `"1-2-G1"`.
    #[must_use]
    pub fn resolve_token(&self, token: &str) -> TokenResolution {
        let mut refs = Vec::new();
        let mut unknown = false;
        let Ok(()) = self.visit_parts(token, &NeverStops, |_, part| match part {
            NamePartKind::Tier(index) => refs.push(index),
            NamePartKind::Unknown => unknown = true,
            NamePartKind::Point | NamePartKind::Prose => {}
        });
        match (refs.is_empty(), unknown) {
            (true, true) => TokenResolution::Unresolved,
            (true, false) => TokenResolution::Ignorable,
            (false, true) => TokenResolution::Partial(refs),
            (false, false) => TokenResolution::Tiers(refs),
        }
    }

    fn visit_parts<P: StopPoll>(
        &self,
        token: &str,
        control: &P,
        mut visit: impl FnMut(&str, NamePartKind),
    ) -> Result<(), P::Stop> {
        if let Some(stop) = control.stop() {
            return Err(stop);
        }
        if let Some(index) = self.name_match(token) {
            visit(token, NamePartKind::Tier(index));
            return Ok(());
        }
        let components = token.split('-').filter(|part| !part.is_empty());
        if components.clone().take(2).count() < 2 {
            visit(token, self.resolve_simple(token));
            return Ok(());
        }
        for part in components {
            if let Some(stop) = control.stop() {
                return Err(stop);
            }
            visit(part, self.resolve_simple(part));
        }
        Ok(())
    }

    /// Resolves a stated name list. Distinct indices are sorted in schedule order and
    /// the original component order and duplicate references remain available in `parts`.
    #[must_use]
    pub fn resolve_names(&self, names: &[String]) -> ResolvedNames {
        let Ok(resolved) = self.resolve_names_with(names, &NeverStops);
        resolved
    }

    pub(super) fn resolve_names_with<P: StopPoll>(
        &self,
        names: &[String],
        control: &P,
    ) -> Result<ResolvedNames, P::Stop> {
        let mut refs = Vec::new();
        let mut parts = Vec::new();
        let mut known = true;
        for token in names {
            self.visit_parts(token, control, |text, kind| {
                if let NamePartKind::Tier(index) = kind {
                    refs.push(index);
                }
                known &= kind != NamePartKind::Unknown;
                parts.push(NamePart {
                    text: text.to_owned(),
                    kind,
                });
            })?;
        }
        refs.sort_unstable();
        refs.dedup();
        let fully = known && !refs.is_empty();
        Ok(ResolvedNames { refs, fully, parts })
    }
}

#[cfg(test)]
mod precedence_tests;
#[cfg(test)]
mod tests;
